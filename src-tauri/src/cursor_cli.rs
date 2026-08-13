use crate::ai_agents::{AiAgentAvailability, AiAgentPermissionMode, AiAgentStreamEvent};
use crate::cli_agent_runtime::AgentStreamRequest;
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

pub fn check_cli() -> AiAgentAvailability {
    crate::cursor_discovery::check_cli()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorModelOption {
    pub id: String,
    pub label: String,
}

pub fn discover_models() -> Result<Vec<CursorModelOption>, String> {
    let binary = crate::cursor_discovery::find_binary()?;
    let target = crate::cli_agent_runtime::command_target_avoiding_windows_cmd_shim(&binary)?;
    let mut command = crate::hidden_command(&target.program);
    crate::cli_agent_runtime::configure_agent_command_environment(&mut command, &binary);
    command
        .args(&target.prefix_args)
        .arg("--list-models")
        .env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Failed to discover Cursor models: {error}"))
        .and_then(|output| parse_cursor_models_command_output(&output))
}

fn parse_cursor_models_command_output(output: &std::process::Output) -> Result<Vec<CursorModelOption>, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");

    if combined.contains("Authentication required") || combined.contains("Not logged in") {
        return Err("Cursor Agent CLI is not authenticated. Run `agent login` in your terminal.".into());
    }

    if output.status.success() {
        return parse_cursor_model_catalog(&combined);
    }

    if let Ok(models) = parse_cursor_model_catalog(&combined) {
        if !models.is_empty() {
            return Ok(models);
        }
    }

    Err("Cursor Agent CLI did not return an available model catalog.".into())
}

pub(crate) fn parse_cursor_model_catalog(catalog: &str) -> Result<Vec<CursorModelOption>, String> {
    let normalized = crate::cli_agent_runtime::strip_ansi_codes(catalog);
    let mut seen: HashSet<String> = HashSet::new();
    let mut models = Vec::new();

    for line in normalized.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line.eq_ignore_ascii_case("available models") {
            continue;
        }
        if line.starts_with("Tip:") {
            continue;
        }

        if let Some((id, label)) = line.split_once(" - ") {
            let id = id.trim().to_string();
            let label = label.trim().to_string();
            if id.is_empty() || label.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            models.push(CursorModelOption { id, label });
            continue;
        }

        if let Some(legacy) = line.strip_prefix("Available models:") {
            for id in legacy.split(',') {
                let id = id.trim().to_string();
                if id.is_empty() || !seen.insert(id.clone()) {
                    continue;
                }
                models.push(CursorModelOption {
                    label: id.clone(),
                    id,
                });
            }
        }
    }

    if models.is_empty() {
        return Err("Cursor Agent CLI returned an empty model catalog.".into());
    }

    Ok(models)
}

pub fn run_agent_stream<F>(request: AgentStreamRequest, emit: F) -> Result<String, String>
where
    F: FnMut(AiAgentStreamEvent),
{
    let binary = crate::cursor_discovery::find_binary()?;
    run_agent_stream_with_binary(&binary, request, emit)
}

fn run_agent_stream_with_binary<F>(
    binary: &Path,
    request: AgentStreamRequest,
    emit: F,
) -> Result<String, String>
where
    F: FnMut(AiAgentStreamEvent),
{
    crate::cursor_config::ensure_workspace_config(&request)?;
    let command = build_cursor_command(binary, &request)?;
    crate::cli_agent_runtime::run_ai_agent_json_stream_with_success_check(
        crate::cli_agent_runtime::JsonLineProcess::new(command, "agent"),
        emit,
        crate::cursor_events::session_id,
        crate::cursor_events::dispatch_event,
        crate::cursor_events::format_error,
        |_| None,
    )
}

fn build_cursor_command(binary: &Path, request: &AgentStreamRequest) -> Result<Command, String> {
    let target = crate::cli_agent_runtime::command_target_avoiding_windows_cmd_shim(binary)?;
    let mut command = crate::hidden_command(&target.program);
    crate::cli_agent_runtime::configure_agent_command_environment(&mut command, binary);
    command.args(&target.prefix_args);
    command
        .args(build_cursor_args(request))
        .current_dir(&request.vault_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

fn build_cursor_args(request: &AgentStreamRequest) -> Vec<String> {
    let prompt =
        crate::cli_agent_runtime::build_prompt(&request.message, request.system_prompt.as_deref());
    let mut args = vec![
        "-p".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--stream-partial-output".into(),
        "--trust".into(),
        "--approve-mcps".into(),
        "--workspace".into(),
        request.vault_path.clone(),
    ];

    if request.permission_mode == AiAgentPermissionMode::PowerUser {
        args.push("--force".into());
    }

    if let Some(model) = request
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        args.push("--model".into());
        args.push(model.into());
    }

    args.push(prompt);
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn request(permission_mode: AiAgentPermissionMode) -> AgentStreamRequest {
        AgentStreamRequest {
            message: "Summarize".into(),
            model: Some("sonnet".into()),
            system_prompt: Some("Use Tolaria conventions".into()),
            vault_path: "/tmp/vault".into(),
            vault_paths: vec!["/team-vault".into()],
            permission_mode,
        }
    }

    #[test]
    fn build_cursor_args_use_headless_streaming_mode() {
        let args = build_cursor_args(&request(AiAgentPermissionMode::Safe));

        assert!(args.contains(&"-p".to_string()));
        assert!(args.contains(&"--output-format".to_string()));
        assert!(args.contains(&"stream-json".to_string()));
        assert!(args.contains(&"--stream-partial-output".to_string()));
        assert!(args.contains(&"--trust".to_string()));
        assert!(args.contains(&"--approve-mcps".to_string()));
        assert!(args.contains(&"--workspace".to_string()));
        assert!(args.contains(&"/tmp/vault".to_string()));
        assert!(args.contains(&"--model".to_string()));
        assert!(args.contains(&"sonnet".to_string()));
        assert!(!args.contains(&"--force".to_string()));
        assert!(args.last().is_some_and(|arg| arg.contains("Summarize")));
    }

    #[test]
    fn build_cursor_args_enable_force_in_power_user_mode() {
        let args = build_cursor_args(&request(AiAgentPermissionMode::PowerUser));
        assert!(args.contains(&"--force".to_string()));
    }

    #[test]
    fn build_cursor_command_sets_vault_cwd() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("agent");
        let command = build_cursor_command(&binary, &request(AiAgentPermissionMode::Safe)).unwrap();

        assert_eq!(command.get_current_dir(), Some(Path::new("/tmp/vault")));
        assert_eq!(command.get_program(), binary.as_os_str());
    }

    #[cfg(unix)]
    fn executable_script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let script = dir.join("agent");
        std::fs::write(&script, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[test]
    fn run_agent_stream_maps_cursor_json_events() {
        let dir = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let binary = executable_script(
            dir.path(),
            r#"printf '%s\n' '{"type":"system","subtype":"init","session_id":"cursor_1"}'
printf '%s\n' '{"type":"assistant","timestamp_ms":1,"message":{"content":[{"type":"text","text":"Done"}]}}'
"#,
        );

        let mut events = Vec::new();
        let session_id = run_agent_stream_with_binary(
            &binary,
            AgentStreamRequest {
                vault_path: vault.path().to_string_lossy().into_owned(),
                ..request(AiAgentPermissionMode::Safe)
            },
            |event| events.push(event),
        )
        .unwrap();

        assert_eq!(session_id, "cursor_1");
        assert!(events.iter().any(|event| matches!(
            event,
            AiAgentStreamEvent::Init { session_id } if session_id == "cursor_1"
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            AiAgentStreamEvent::TextDelta { text } if text == "Done"
        )));
        assert!(matches!(events.last(), Some(AiAgentStreamEvent::Done)));
    }

    #[test]
    fn parse_cursor_model_catalog_reads_multiline_rows() {
        let catalog = r"Available models

auto - Auto (default)
gpt-5.3-codex - Codex 5.3
claude-opus-4-8-thinking-high-fast - Opus 4.8 1M Thinking Fast

Tip: use --model <id> to choose a model
";
        let models = parse_cursor_model_catalog(catalog).unwrap();

        assert_eq!(
            models,
            vec![
                CursorModelOption {
                    id: "auto".into(),
                    label: "Auto (default)".into(),
                },
                CursorModelOption {
                    id: "gpt-5.3-codex".into(),
                    label: "Codex 5.3".into(),
                },
                CursorModelOption {
                    id: "claude-opus-4-8-thinking-high-fast".into(),
                    label: "Opus 4.8 1M Thinking Fast".into(),
                },
            ]
        );
    }

    #[test]
    fn parse_cursor_model_catalog_strips_ansi_and_deduplicates() {
        let catalog = "\x1b[36mauto\x1b[39m \x1b[2m- Auto\x1b[22m\nauto - Duplicate\n";
        let models = parse_cursor_model_catalog(catalog).unwrap();

        assert_eq!(
            models,
            vec![CursorModelOption {
                id: "auto".into(),
                label: "Auto".into(),
            }]
        );
    }

    #[test]
    fn parse_cursor_model_catalog_supports_legacy_one_line_format() {
        let models =
            parse_cursor_model_catalog("Available models: auto, gpt-5.3-codex, sonnet-4").unwrap();

        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "auto");
        assert_eq!(models[1].id, "gpt-5.3-codex");
        assert_eq!(models[2].id, "sonnet-4");
    }

    #[test]
    fn parse_cursor_models_command_output_surfaces_auth_errors() {
        let output = crate::hidden_command("false")
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let mut output = output;
        output.stderr = b"Authentication required. Run 'agent login'".to_vec();

        let error = parse_cursor_models_command_output(&output).unwrap_err();
        assert!(error.contains("not authenticated"));
    }

    #[cfg(unix)]
    #[test]
    fn discover_models_runs_list_models_command() {
        let dir = tempfile::tempdir().unwrap();
        let binary = executable_script(
            dir.path(),
            r#"printf '%s\n' 'Available models' '' 'auto - Auto (default)' 'gpt-5.3-codex - Codex 5.3'
"#,
        );

        let target =
            crate::cli_agent_runtime::command_target_avoiding_windows_cmd_shim(&binary).unwrap();
        let mut command = crate::hidden_command(&target.program);
        command.args(&target.prefix_args).arg("--list-models");
        let output = command.output().unwrap();
        let models = parse_cursor_models_command_output(&output).unwrap();

        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "auto");
        assert_eq!(models[1].id, "gpt-5.3-codex");
    }
}
