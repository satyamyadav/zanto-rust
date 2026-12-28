//! What of a long chat is sent to the model.
//! shortcut: a fixed number of turns, whatever their size; 2c counts everything against the
//! window and uses `summarize` for the rest (02 section 5).

use super::ChatError;
use super::turn::Model;
use crate::models::{ModelEvent, ModelRequest};
use crate::settings::Tuning;
use futures::StreamExt;
use genai::chat::{ChatMessage, ChatRole};

/// Turns sent to the model. A turn is a question with everything up to the next one.
const TURNS: usize = 20;

/// The newest turns, without empty answers.
pub(super) fn to_send(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let turns = split_into_turns(messages);
    let start = turns.len().saturating_sub(TURNS);
    let empty = |m: &ChatMessage| {
        matches!(m.role, ChatRole::Assistant)
            && !m.content.contains_tool_call()
            && m.content.joined_texts().is_none_or(|t| t.trim().is_empty())
    };
    turns[start..]
        .iter()
        .flatten()
        .filter(|m| !empty(m))
        .cloned()
        .collect()
}

/// Split messages into conversation turns at non-system `User` boundaries; system
/// messages are excluded (the caller injects them).
fn split_into_turns(messages: &[ChatMessage]) -> Vec<Vec<ChatMessage>> {
    let conv: Vec<&ChatMessage> = messages
        .iter()
        .filter(|m| !matches!(m.role, ChatRole::System))
        .collect();

    let mut turns: Vec<Vec<ChatMessage>> = Vec::new();
    let mut current: Vec<ChatMessage> = Vec::new();
    for msg in conv {
        if matches!(msg.role, ChatRole::User) && !current.is_empty() {
            turns.push(std::mem::take(&mut current));
        }
        current.push(msg.clone());
    }
    if !current.is_empty() {
        turns.push(current);
    }
    turns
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

/// A short text in place of `messages`.
pub async fn summarize(model: &Model<'_>, messages: &[ChatMessage]) -> Result<String, ChatError> {
    let request = ModelRequest {
        model: model.name.clone(),
        system: SUMMARY_PROMPT.into(),
        messages: vec![ChatMessage::user(render_transcript(messages))],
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
    }
    Ok(summary)
}

/// Render messages as a plain `role: text` transcript, skipping empty content.
fn render_transcript(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for msg in messages {
        let Some(text) = msg.content.first_text() else {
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
    use crate::models::{FakeClient, Step};

    #[test]
    fn the_newest_turns_are_sent_without_empty_answers() {
        let mut all = vec![ChatMessage::system("old")];
        for i in 0..TURNS + 2 {
            all.push(ChatMessage::user(format!("q{i}")));
            all.push(ChatMessage::assistant(if i == 5 { " " } else { "a" }));
        }
        let sent = to_send(&all);
        assert_eq!(sent.len(), TURNS * 2 - 1);
        assert_eq!(sent[0].content.first_text(), Some("q2"));
    }

    #[test]
    fn the_title_is_the_start_of_the_first_question() {
        let long = "ä".repeat(80);
        let all = [ChatMessage::assistant("hi"), ChatMessage::user(long)];
        assert_eq!(auto_title(&all), "ä".repeat(60));
        assert_eq!(auto_title(&[]), "untitled");
    }

    #[tokio::test]
    async fn a_summary_asks_the_model_with_the_text_only() {
        let client = FakeClient::new([vec![Step::text("They "), Step::text("met.")]]);
        let model = Model {
            client: &client,
            name: "m".into(),
            window: 1000,
            tuning: Tuning::default(),
        };
        let old = [ChatMessage::user("Hello"), ChatMessage::assistant("")];
        assert_eq!(summarize(&model, &old).await.unwrap(), "They met.");
        let sent = &client.requests()[0];
        assert_eq!(sent.messages[0].content.first_text(), Some("user: Hello\n"));
        assert!(sent.tools.is_empty());
    }
}
