//! Tool calls that a model wrote as text.

use genai::chat::ToolCall;
use serde_json::Value;

/// The calls, if the **whole** answer is one JSON call or a list of them, each of a tool that
/// is offered. Otherwise it is text.
pub(super) fn extract_raw_tool_calls(text: &str, offered: &[String]) -> Vec<ToolCall> {
    let mut text = text.trim();
    // Some models put it into a code block.
    if let Some(inner) = text.strip_prefix("```") {
        let inner = inner.strip_prefix("json").unwrap_or(inner);
        text = inner.strip_suffix("```").unwrap_or(inner).trim();
    }
    let all = match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(all)) => all,
        Ok(one) => vec![one],
        Err(_) => return Vec::new(),
    };
    let call = |v: &Value| {
        let name = v.get("name")?.as_str()?;
        let args = v.get("arguments")?;
        offered.iter().any(|o| o == name).then(|| ToolCall {
            call_id: format!(
                "fallback-{}",
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            ),
            fn_name: name.to_string(),
            fn_arguments: args.clone(),
            thought_signatures: None,
        })
    };
    all.iter()
        .map(call)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_answer_that_names_offered_tools_is_a_call() {
        let offered = vec!["run".to_string()];
        let calls = |t: &str| extract_raw_tool_calls(t, &offered).len();
        let one = r#"{"name":"run","arguments":{"cmd":"echo }"}}"#;
        assert_eq!(calls(one), 1);
        assert_eq!(calls(&format!("[{one},{one}]")), 2);
        assert_eq!(calls(&format!("```json\n{one}\n```")), 1);
        assert_eq!(calls(&format!("For example: {one}")), 0);
        assert_eq!(calls(r#"{"name":"other","arguments":{}}"#), 0);
    }
}
