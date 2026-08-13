use crate::ai_agents::AiAgentAvailability;
use std::path::{Path, PathBuf};

pub(crate) fn check_cli() -> AiAgentAvailability {
    crate::cli_agent_runtime::check_cli_availability(find_binary)
}

pub(crate) fn find_binary() -> Result<PathBuf, String> {
    // The Cursor CLI binary is named `agent`, so skip generic PATH lookup and resolve
    // only from known Cursor install locations to avoid picking up unrelated tools.
    crate::cli_agent_runtime::find_executable_binary_candidate(
        cursor_binary_candidates(),
        "Cursor Agent CLI",
    )?
    .ok_or_else(|| {
        "Cursor Agent CLI not found. Install it: https://cursor.com/docs/cli/installation".into()
    })
}

fn cursor_binary_candidates() -> Vec<PathBuf> {
    dirs::home_dir()
        .map(|home| cursor_binary_candidates_for_home(&home))
        .unwrap_or_default()
}

fn cursor_binary_candidates_for_home(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local/bin/agent"),
        home.join(".local/bin/agent.exe"),
        home.join(".local/bin/agent.cmd"),
        home.join(".cursor/bin/agent"),
        home.join(".cursor/bin/agent.exe"),
        home.join(".local/share/mise/shims/agent"),
        home.join(".local/share/mise/shims/agent.exe"),
        home.join(".asdf/shims/agent"),
        home.join(".asdf/shims/agent.exe"),
        home.join(".npm-global/bin/agent"),
        home.join(".npm-global/bin/agent.cmd"),
        home.join(".npm-global/bin/agent.exe"),
        home.join(".linuxbrew/bin/agent"),
        home.join("AppData/Local/cursor-agent/agent.exe"),
        home.join("AppData/Local/cursor-agent/agent.cmd"),
        home.join("AppData/Roaming/npm/agent.cmd"),
        home.join("AppData/Roaming/npm/agent.exe"),
        PathBuf::from("/home/linuxbrew/.linuxbrew/bin/agent"),
        PathBuf::from("/usr/local/bin/agent"),
        PathBuf::from("/opt/homebrew/bin/agent"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_candidates_include_supported_installs() {
        let home = PathBuf::from("/Users/alex");
        let candidates = cursor_binary_candidates_for_home(&home);
        let expected = [
            home.join(".local/bin/agent"),
            home.join(".cursor/bin/agent"),
            home.join(".local/share/mise/shims/agent"),
            PathBuf::from("/opt/homebrew/bin/agent"),
        ];

        for candidate in expected {
            assert!(
                candidates.contains(&candidate),
                "missing {}",
                candidate.display()
            );
        }
    }
}
