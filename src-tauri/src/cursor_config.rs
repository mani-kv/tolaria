use crate::ai_agents::AiAgentPermissionMode;
use crate::cli_agent_runtime::AgentStreamRequest;
use serde_json::{Map, Value};
use std::path::Path;

pub(crate) fn ensure_workspace_config(request: &AgentStreamRequest) -> Result<(), String> {
    ensure_workspace_mcp_config(request)?;
    ensure_workspace_permissions(request)
}

fn ensure_workspace_mcp_config(request: &AgentStreamRequest) -> Result<(), String> {
    let mcp_server_path = crate::cli_agent_runtime::mcp_server_path_string()?;
    write_workspace_mcp_config(
        &request.vault_path,
        &request.vault_paths,
        &mcp_server_path,
        request.permission_mode,
    )
}

fn write_workspace_mcp_config(
    vault_path: &str,
    vault_paths: &[String],
    mcp_server_path: &str,
    permission_mode: AiAgentPermissionMode,
) -> Result<(), String> {
    let config_dir = Path::new(vault_path).join(".cursor");
    std::fs::create_dir_all(&config_dir)
        .map_err(|error| format!("Failed to create .cursor directory: {error}"))?;

    let config_path = config_dir.join("mcp.json");
    let mut config = read_json_object(&config_path)?;
    let overlay = tolaria_mcp_server(mcp_server_path, vault_path, vault_paths);

    match permission_mode {
        AiAgentPermissionMode::Safe => {
            config = Value::Object(Map::from_iter([(
                "mcpServers".to_string(),
                Value::Object(Map::from_iter([("tolaria".to_string(), overlay)])),
            )]));
        }
        AiAgentPermissionMode::PowerUser => {
            let servers_value = config
                .as_object_mut()
                .ok_or("Invalid mcp.json: not an object")?
                .entry("mcpServers")
                .or_insert_with(|| Value::Object(Map::new()));
            let servers = servers_value
                .as_object_mut()
                .ok_or("Invalid mcp.json: mcpServers is not an object")?;
            servers.insert("tolaria".to_string(), overlay);
        }
    }

    std::fs::write(
        &config_path,
        serde_json::to_string_pretty(&config)
            .map_err(|error| format!("Failed to serialize Cursor MCP config: {error}"))?,
    )
    .map_err(|error| format!("Failed to write .cursor/mcp.json: {error}"))?;

    Ok(())
}

fn ensure_workspace_permissions(request: &AgentStreamRequest) -> Result<(), String> {
    let config_dir = Path::new(&request.vault_path).join(".cursor");
    std::fs::create_dir_all(&config_dir)
        .map_err(|error| format!("Failed to create .cursor directory: {error}"))?;

    let config_path = config_dir.join("cli.json");
    let config = match request.permission_mode {
        AiAgentPermissionMode::Safe => safe_permissions_config(),
        AiAgentPermissionMode::PowerUser => power_user_permissions_config(),
    };

    std::fs::write(
        &config_path,
        serde_json::to_string_pretty(&config)
            .map_err(|error| format!("Failed to serialize Cursor CLI permissions: {error}"))?,
    )
    .map_err(|error| format!("Failed to write .cursor/cli.json: {error}"))?;

    Ok(())
}

fn safe_permissions_config() -> Value {
    serde_json::json!({
        "permissions": {
            "allow": [
                "Read(**)",
                "Write(**)",
                "Mcp(tolaria:*)"
            ],
            "deny": [
                "Shell(*)"
            ]
        }
    })
}

fn power_user_permissions_config() -> Value {
    serde_json::json!({
        "permissions": {
            "allow": [
                "Read(**)",
                "Write(**)",
                "Shell(*)",
                "Mcp(*:*)"
            ],
            "deny": []
        }
    })
}

fn tolaria_mcp_server(mcp_server_path: &str, vault_path: &str, vault_paths: &[String]) -> Value {
    crate::cli_agent_runtime::tolaria_node_mcp_server(
        mcp_server_path,
        vault_path,
        vault_paths,
        true,
    )
}

fn read_json_object(config_path: &Path) -> Result<Value, String> {
    if !config_path.exists() {
        return Ok(Value::Object(Map::new()));
    }

    let raw = std::fs::read_to_string(config_path)
        .map_err(|error| format!("Failed to read .cursor/mcp.json: {error}"))?;
    serde_json::from_str(&raw).map_err(|error| format!("Invalid .cursor/mcp.json: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_agents::AiAgentPermissionMode;

    #[test]
    fn safe_mode_writes_tolaria_only_mcp_config() {
        let vault = tempfile::tempdir().unwrap();
        let config_path = vault.path().join(".cursor").join("mcp.json");
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(
            &config_path,
            r#"{"mcpServers":{"github":{"command":"github-mcp"}}}"#,
        )
        .unwrap();

        write_workspace_mcp_config(
            vault.path().to_str().unwrap(),
            &[],
            "/mcp/index.js",
            AiAgentPermissionMode::Safe,
        )
        .unwrap();

        let config: Value = serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
        assert!(config["mcpServers"]["github"].is_null());
        assert_eq!(config["mcpServers"]["tolaria"]["args"][0], "/mcp/index.js");
    }

    #[test]
    fn workspace_cli_config_uses_cursor_agent_schema() {
        let vault = tempfile::tempdir().unwrap();
        let request = AgentStreamRequest {
            message: "hello".into(),
            model: None,
            system_prompt: None,
            vault_path: vault.path().to_string_lossy().into_owned(),
            vault_paths: Vec::new(),
            permission_mode: AiAgentPermissionMode::Safe,
        };

        ensure_workspace_permissions(&request).unwrap();

        let config: Value =
            serde_json::from_str(&std::fs::read_to_string(vault.path().join(".cursor/cli.json")).unwrap())
                .unwrap();
        assert!(config.get("permissions").is_some());
        assert!(config.get("version").is_none());
        assert!(config.get("editor").is_none());
    }

    #[test]
    fn power_user_mode_preserves_other_mcp_servers() {
        let vault = tempfile::tempdir().unwrap();
        let config_path = vault.path().join(".cursor").join("mcp.json");
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(
            &config_path,
            r#"{"mcpServers":{"github":{"command":"github-mcp"}}}"#,
        )
        .unwrap();

        write_workspace_mcp_config(
            vault.path().to_str().unwrap(),
            &[],
            "/mcp/index.js",
            AiAgentPermissionMode::PowerUser,
        )
        .unwrap();

        let config: Value = serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
        assert_eq!(config["mcpServers"]["github"]["command"], "github-mcp");
        assert_eq!(config["mcpServers"]["tolaria"]["args"][0], "/mcp/index.js");
    }
}
