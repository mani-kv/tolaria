use crate::ai_agents::AiAgentStreamEvent;

pub(crate) fn session_id(json: &serde_json::Value) -> Option<&str> {
    json["session_id"].as_str()
}

pub(crate) fn dispatch_event<F>(json: &serde_json::Value, emit: &mut F)
where
    F: FnMut(AiAgentStreamEvent),
{
    match json["type"].as_str() {
        Some("system") if json["subtype"].as_str() == Some("init") => {
            if let Some(session_id) = session_id(json) {
                emit(AiAgentStreamEvent::Init {
                    session_id: session_id.to_string(),
                });
            }
        }
        Some("assistant") => emit_assistant(json, emit),
        Some("tool_call") => emit_tool_call(json, emit),
        Some("result") if json["is_error"].as_bool() == Some(true) => {
            if let Some(message) = json["result"].as_str().filter(|value| !value.is_empty()) {
                emit(AiAgentStreamEvent::Error {
                    message: message.to_string(),
                });
            }
        }
        _ => {}
    }
}

fn emit_assistant<F>(json: &serde_json::Value, emit: &mut F)
where
    F: FnMut(AiAgentStreamEvent),
{
    let has_timestamp = json.get("timestamp_ms").is_some();
    let has_model_call_id = json.get("model_call_id").is_some();
    if has_timestamp && has_model_call_id {
        return;
    }
    if !has_timestamp && !has_model_call_id {
        return;
    }

    if let Some(text) = assistant_text(json).filter(|text| !text.is_empty()) {
        emit(AiAgentStreamEvent::TextDelta {
            text: text.to_string(),
        });
    }
}

fn assistant_text(json: &serde_json::Value) -> Option<&str> {
    json["message"]["content"]
        .as_array()?
        .iter()
        .find_map(|item| item["text"].as_str())
}

fn emit_tool_call<F>(json: &serde_json::Value, emit: &mut F)
where
    F: FnMut(AiAgentStreamEvent),
{
    let call_id = json["call_id"]
        .as_str()
        .or_else(|| json["tool_call"]["writeToolCall"]["args"]["toolCallId"].as_str())
        .unwrap_or("tool")
        .to_string();

    match json["subtype"].as_str() {
        Some("started") => {
            emit(AiAgentStreamEvent::ToolStart {
                tool_name: tool_name(json).unwrap_or("tool").to_string(),
                tool_id: call_id,
                input: tool_input(json),
            });
        }
        Some("completed") => {
            emit(AiAgentStreamEvent::ToolDone {
                tool_id: call_id,
                output: tool_output(json),
            });
        }
        _ => {}
    }
}

fn tool_name(json: &serde_json::Value) -> Option<&str> {
    let tool_call = json.get("tool_call")?;
    if tool_call.get("readToolCall").is_some() {
        return Some("read");
    }
    if tool_call.get("writeToolCall").is_some() {
        return Some("write");
    }
    tool_call["function"]["name"].as_str()
}

fn tool_input(json: &serde_json::Value) -> Option<String> {
    let tool_call = json.get("tool_call")?;
    for key in ["readToolCall", "writeToolCall"] {
        if let Some(args) = tool_call.get(key).and_then(|value| value.get("args")) {
            return Some(args.to_string());
        }
    }
    tool_call.get("function").map(|value| value.to_string())
}

fn tool_output(json: &serde_json::Value) -> Option<String> {
    let tool_call = json.get("tool_call")?;
    for key in ["readToolCall", "writeToolCall"] {
        if let Some(result) = tool_call.get(key).and_then(|value| value.get("result")) {
            return Some(result.to_string());
        }
    }
    None
}

pub(crate) fn format_error(stderr_output: String, status: String) -> String {
    let lower = stderr_output.to_ascii_lowercase();
    if ["auth", "login", "sign in", "api key", "token", "unauthorized"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        return "Cursor Agent CLI is not authenticated. Run `agent login` in your terminal, then retry in Tolaria.".into();
    }

    if stderr_output.trim().is_empty() {
        format!("agent exited with status {status}")
    } else {
        stderr_output.lines().take(3).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_assistant_streaming_delta_emits_text() {
        let json = serde_json::json!({
            "type": "assistant",
            "timestamp_ms": 1,
            "message": {
                "content": [{ "type": "text", "text": "Hello" }]
            }
        });
        let mut events = Vec::new();
        dispatch_event(&json, &mut |event| events.push(event));
        assert!(matches!(
            events.as_slice(),
            [AiAgentStreamEvent::TextDelta { text }] if text == "Hello"
        ));
    }

    #[test]
    fn dispatch_tool_call_started_and_completed() {
        let started = serde_json::json!({
            "type": "tool_call",
            "subtype": "started",
            "call_id": "call_1",
            "tool_call": {
                "readToolCall": { "args": { "path": "README.md" } }
            }
        });
        let completed = serde_json::json!({
            "type": "tool_call",
            "subtype": "completed",
            "call_id": "call_1",
            "tool_call": {
                "readToolCall": {
                    "args": { "path": "README.md" },
                    "result": { "success": { "content": "hello" } }
                }
            }
        });

        let mut events = Vec::new();
        dispatch_event(&started, &mut |event| events.push(event));
        dispatch_event(&completed, &mut |event| events.push(event));

        assert!(matches!(
            &events[0],
            AiAgentStreamEvent::ToolStart { tool_name, tool_id, .. }
                if tool_name == "read" && tool_id == "call_1"
        ));
        assert!(matches!(
            &events[1],
            AiAgentStreamEvent::ToolDone { tool_id, .. } if tool_id == "call_1"
        ));
    }
}
