//! Tool calls that a model wrote as text.

use genai::chat::ToolCall;

/// Scan `text` for JSON objects with `name` + `arguments` keys that look like
/// tool calls the model produced in raw text form (genai failed to parse them).
pub(super) fn extract_raw_tool_calls(text: &str) -> Vec<ToolCall> {
    let mut result = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }

        let start = i;
        let mut depth = 0i32;
        let mut j = i;
        let mut found_end = false;
        // Track string/escape state so braces inside JSON string values (e.g.
        // {"cmd":"echo }"}) don't prematurely close the object. The delimiters
        // (" \ { }) are all ASCII, so scanning bytes is UTF-8 safe.
        let mut in_string = false;
        let mut escaped = false;

        while j < bytes.len() {
            let c = bytes[j];
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    in_string = false;
                }
            } else {
                match c {
                    b'"' => in_string = true,
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            found_end = true;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            j += 1;
        }

        if found_end {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text[start..=j])
                && let (Some(name), Some(args)) =
                    (v.get("name").and_then(|n| n.as_str()), v.get("arguments"))
            {
                result.push(ToolCall {
                    call_id: format!(
                        "fallback-{}",
                        &uuid::Uuid::new_v4().simple().to_string()[..8]
                    ),
                    fn_name: name.to_string(),
                    fn_arguments: args.clone(),
                    thought_signatures: None,
                });
            }
            i = j + 1;
        } else {
            break;
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_and_quotes_inside_a_string_dont_end_the_call() {
        let calls = extract_raw_tool_calls(
            r#"noise {"name":"run_command","arguments":{"cmd":"echo }"}} tail"#,
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].fn_name, "run_command");
        assert_eq!(calls[0].fn_arguments["cmd"], "echo }");
        let calls = extract_raw_tool_calls(r#"{"name":"say","arguments":{"text":"a \" b }"}}"#);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].fn_arguments["text"], r#"a " b }"#);
    }
}
