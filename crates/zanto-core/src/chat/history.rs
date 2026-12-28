//! What of a long chat is sent to the model (02 section 5). Everything is counted; the history
//! is cut only between units, so that a tool result never stands without its call.

use super::ChatError;
use super::turn::Model;
use crate::models::{ModelEvent, ModelRequest};
use crate::settings::Tuning;
use futures::StreamExt;
use genai::chat::{ChatMessage, ChatRole, ContentPart, MessageContent, ToolResponse};
use std::ops::Range;

/// Tool results of older turns above this many characters are sent shortened.
const OLD_RESULT: usize = 2000;
const PICTURE: usize = 1600;
const SHORTENED: &str = " [shortened]";

/// A saved message and where it is in the chat.
pub(super) type Placed = (usize, ChatMessage);

/// Tokens of prose.
pub(super) fn estimate(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// Tokens of JSON and tool results.
pub(super) fn estimate_json(text: &str) -> usize {
    text.chars().count().div_ceil(3)
}

pub(super) fn tokens(message: &ChatMessage) -> usize {
    let part = |p: &ContentPart| match p {
        ContentPart::Text(t) => estimate(t),
        ContentPart::Binary(_) => PICTURE,
        ContentPart::ToolCall(c) => {
            estimate_json(&c.fn_name) + estimate_json(&c.fn_arguments.to_string())
        }
        ContentPart::ToolResponse(r) => estimate_json(&r.content),
        _ => 0,
    };
    4 + message.content.parts().iter().map(part).sum::<usize>()
}

/// At most `most` characters, and a mark.
pub(super) fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}{SHORTENED}", &text[..at]),
        None => text.to_string(),
    }
}

fn shorten_results(message: &ChatMessage, most: usize) -> ChatMessage {
    let parts = message.content.clone().into_parts().into_iter();
    let parts = parts.map(|p| match p {
        ContentPart::ToolResponse(r) => ContentPart::ToolResponse(ToolResponse {
            content: cut(&r.content, most),
            ..r
        }),
        other => other,
    });
    ChatMessage {
        content: MessageContent::from_parts(parts.collect::<Vec<_>>()),
        ..message.clone()
    }
}

/// Without empty answers, and with a result for every call: a crash can leave one without.
pub(super) fn tidy(messages: Vec<Placed>) -> Vec<Placed> {
    let mut out: Vec<Placed> = Vec::new();
    let mut open: Vec<(usize, String)> = Vec::new();
    let close = |out: &mut Vec<Placed>, open: &mut Vec<(usize, String)>| {
        for (at, id) in open.drain(..) {
            let answer = ToolResponse::new(id, super::tools::STOPPED);
            out.push((at, ChatMessage::from(answer)));
        }
    };
    for (at, m) in messages {
        let empty = matches!(m.role, ChatRole::Assistant)
            && !m.content.contains_tool_call()
            && m.content.joined_texts().is_none_or(|t| t.trim().is_empty());
        if empty || matches!(m.role, ChatRole::System) {
            continue;
        }
        if matches!(m.role, ChatRole::Tool) {
            let ids = m.content.tool_responses();
            open.retain(|(_, id)| ids.iter().all(|r| r.call_id != *id));
        } else {
            close(&mut out, &mut open);
            let calls = m.content.tool_calls();
            open.extend(calls.into_iter().map(|c| (at, c.call_id.clone())));
        }
        out.push((at, m));
    }
    close(&mut out, &mut open);
    out
}

/// An older turn is one unit; in the running turn the question, and each answer with its results.
fn units(messages: &[Placed], current: usize) -> Vec<Range<usize>> {
    let mut units: Vec<Range<usize>> = Vec::new();
    for (i, (_, m)) in messages.iter().enumerate() {
        let starts = match m.role {
            ChatRole::User => true,
            ChatRole::Assistant => i > current,
            _ => false,
        };
        match units.last_mut() {
            Some(last) if !starts => last.end = i + 1,
            _ => units.push(i..i + 1),
        }
    }
    units
}

pub(super) struct Fit {
    pub send: Vec<ChatMessage>,
    /// To be summarized: not sent any more.
    pub dropped: Vec<ChatMessage>,
    /// The last position that was dropped.
    pub upto: Option<usize>,
}

/// `messages`: tidied. `after`: what a summary covers already. None: the newest unit and the
/// question don't fit, also when shortened.
pub(super) fn fit(messages: &[Placed], after: Option<usize>, budget: usize) -> Option<Fit> {
    let question = messages
        .iter()
        .rposition(|(_, m)| matches!(m.role, ChatRole::User))?;
    let kept: Vec<Placed> = messages
        .iter()
        .enumerate()
        .filter(|(i, (at, _))| *i == question || after.is_none_or(|a| *at > a))
        .map(|(_, p)| p.clone())
        .collect();
    let question = kept
        .iter()
        .rposition(|(_, m)| matches!(m.role, ChatRole::User))?;
    let mut send: Vec<ChatMessage> = kept
        .iter()
        .enumerate()
        .map(|(i, (_, m))| match i < question {
            true => shorten_results(m, OLD_RESULT),
            false => m.clone(),
        })
        .collect();
    let units = units(&kept, question);
    let size = |send: &[ChatMessage], units: &[Range<usize>], gone: &[bool]| -> usize {
        let live = units.iter().zip(gone).filter(|(_, g)| !**g);
        live.flat_map(|(u, _)| &send[u.clone()]).map(tokens).sum()
    };
    let mut gone = vec![false; units.len()];
    let mut total = size(&send, &units, &gone);
    if total * 10 > budget * 8 {
        for i in 0..units.len().saturating_sub(1) {
            if total * 2 <= budget {
                break;
            }
            if units[i].contains(&question) {
                continue;
            }
            gone[i] = true;
            total = size(&send, &units, &gone);
        }
    }
    // Still too long: shorten what the tools found, the longest first.
    let mut most = budget.saturating_mul(3);
    while total > budget && most > 0 {
        most /= 2;
        send = send.iter().map(|m| shorten_results(m, most)).collect();
        total = size(&send, &units, &gone);
    }
    if total > budget {
        return None;
    }
    let mut fit = Fit {
        send: Vec::new(),
        dropped: Vec::new(),
        upto: None,
    };
    for (unit, gone) in units.into_iter().zip(gone) {
        for i in unit {
            if gone {
                fit.dropped.push(kept[i].1.clone());
                fit.upto = Some(kept[i].0);
            } else {
                fit.send.push(send[i].clone());
            }
        }
    }
    Some(fit)
}

/// Auto-generate a title from the first user message in the session.
pub fn auto_title(messages: &[ChatMessage]) -> String {
    for msg in messages {
        if matches!(msg.role, ChatRole::User)
            && let Some(text) = msg.content.first_text()
        {
            let t: String = text.chars().take(60).collect();
            if !t.is_empty() {
                return t;
            }
        }
    }
    "untitled".to_string()
}

/// System instruction steering the model toward a tight, factual recap.
const SUMMARY_PROMPT: &str = "You are summarizing an ongoing conversation so it can \
continue with less context. Write a concise running summary of the messages below: \
capture decisions, facts, open questions, and any state needed to keep going. Omit \
pleasantries and filler. Use terse prose or bullets. Do not add information that is \
not present.";

/// A short text in place of `old` and `messages`.
pub(super) async fn summarize(
    model: &Model<'_>,
    old: Option<&str>,
    messages: &[ChatMessage],
) -> Result<String, ChatError> {
    let mut text = old.map_or_else(String::new, |o| format!("Summary so far:\n{o}\n\n"));
    text.push_str(&render_transcript(messages));
    let request = ModelRequest {
        model: model.name.clone(),
        system: SUMMARY_PROMPT.into(),
        // The request itself must fit: about half the window.
        messages: vec![ChatMessage::user(cut(&text, model.window * 2))],
        tools: Vec::new(),
        options: Tuning::default(),
        window: model.window,
    };
    let mut events = model.client.stream(request).await?;
    let mut summary = String::new();
    while let Some(event) = events.next().await {
        if let ModelEvent::Text(text) = event? {
            summary.push_str(&text);
        }
        // More is cut off below, and a server could send without end.
        if summary.len() > model.window * 4 {
            break;
        }
    }
    if summary.trim().is_empty() {
        return Err(ChatError::new(
            super::ErrorCode::Empty,
            Some(model.provider),
            "",
        ));
    }
    // At most a quarter of the window.
    Ok(cut(&summary, model.window))
}

/// Render messages as a plain `role: text` transcript, skipping empty content.
fn render_transcript(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for msg in messages {
        let results = msg.content.tool_responses();
        let found = results.first().map(|r| cut(&r.content, 500));
        let Some(text) = msg.content.first_text().map(str::to_string).or(found) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let role = match msg.role {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::System => "system",
            ChatRole::Tool => "tool",
        };
        out.push_str(role);
        out.push_str(": ");
        out.push_str(text);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat() -> Vec<Placed> {
        let mut all = Vec::new();
        for turn in 0..6 {
            all.push(ChatMessage::user(format!("question {turn}")));
            for round in 0..3 {
                let id = format!("{turn}-{round}");
                all.push(ChatMessage::from(vec![genai::chat::ToolCall {
                    call_id: id.clone(),
                    fn_name: "look".into(),
                    fn_arguments: json!({"month": turn}),
                    thought_signatures: None,
                }]));
                let found = "x".repeat(if round == 1 { 6000 } else { 300 });
                all.push(ChatMessage::from(ToolResponse::new(id, found)));
            }
            all.push(ChatMessage::assistant("done ".repeat(40)));
        }
        all.into_iter().enumerate().collect()
    }

    #[test]
    fn at_every_size_calls_and_results_stay_together_and_the_question_is_there() {
        let mut all = chat();
        // The running turn: the last answer isn't there yet.
        all.pop();
        for step in 0..300 {
            let budget = 40 + step * 40;
            let Some(fit) = fit(&all, None, budget) else {
                assert!(budget < 2000, "{budget}");
                continue;
            };
            assert!(fit.send.iter().map(tokens).sum::<usize>() <= budget);
            let mut calls = Vec::new();
            for m in &fit.send {
                calls.extend(m.content.tool_calls().iter().map(|c| c.call_id.clone()));
                for r in m.content.tool_responses() {
                    assert!(calls.contains(&r.call_id), "{budget}");
                }
            }
            let question = |m: &ChatMessage| m.content.first_text() == Some("question 5");
            assert!(fit.send.iter().any(question), "{budget}");
            assert_eq!(fit.upto.is_none(), fit.dropped.is_empty());
        }
    }

    #[test]
    fn a_huge_result_is_shortened_and_nothing_is_dropped_twice() {
        let mut all = chat();
        all.pop();
        let last = all.len() - 1;
        all[last].1 = ChatMessage::from(ToolResponse::new("5-2", "y".repeat(2_000_000)));
        assert!(tokens(&all[last].1) > 600_000);
        let first = fit(&all, None, 3000).unwrap();
        assert!(first.send.iter().map(tokens).sum::<usize>() <= 3000);
        let again = fit(&all, first.upto, 3000).unwrap();
        assert!(again.upto.is_none_or(|u| Some(u) > first.upto));
    }

    #[test]
    fn empty_answers_go_and_open_calls_get_a_result() {
        let calls = ChatMessage::from(vec![genai::chat::ToolCall {
            call_id: "1".into(),
            fn_name: "look".into(),
            fn_arguments: json!({}),
            thought_signatures: None,
        }]);
        let all = vec![
            ChatMessage::user("q"),
            ChatMessage::assistant(" "),
            calls,
            ChatMessage::user("again"),
        ];
        let tidied = tidy(all.into_iter().enumerate().collect());
        assert_eq!(tidied.len(), 4);
        assert_eq!(tidied[2].1.content.tool_responses()[0].call_id, "1");
    }

    #[test]
    fn the_title_is_the_start_of_the_first_question() {
        let long = "ä".repeat(80);
        let all = [ChatMessage::assistant("hi"), ChatMessage::user(long)];
        assert_eq!(auto_title(&all), "ä".repeat(60));
        assert_eq!(auto_title(&[]), "untitled");
    }
}
