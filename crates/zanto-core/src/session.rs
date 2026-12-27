use crate::store::OpenError;
use genai::chat::{ChatMessage, ChatRole};
use std::time::{SystemTime, UNIX_EPOCH};

// ---- Error ----

#[derive(Debug)]
pub enum SessionError {
    Db(rusqlite::Error),
    Open(OpenError),
    Json(serde_json::Error),
    NotFound(String),
    AmbiguousPrefix(String),
    NoDataDir,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(e) => write!(f, "database error: {e}"),
            Self::Open(e) => write!(f, "{e}"),
            Self::Json(e) => write!(f, "json error: {e}"),
            Self::NotFound(id) => write!(f, "session not found: {id}"),
            Self::AmbiguousPrefix(p) => write!(f, "ambiguous session prefix: {p}"),
            Self::NoDataDir => write!(f, "could not resolve app data directory"),
        }
    }
}

impl std::error::Error for SessionError {}
impl From<rusqlite::Error> for SessionError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}
impl From<OpenError> for SessionError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}
impl From<serde_json::Error> for SessionError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

// ---- Structs ----

pub struct Session {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub app_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub archived: bool,
    pub summary: Option<String>,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub app_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub message_count: usize,
    pub archived: bool,
}

pub enum ContextPolicy {
    All,
    LastNTurns {
        max_turns: usize,
    },
    /// Keep the last `keep_last` turns verbatim; when older turns exist, prepend
    /// the session's stored running `summary` (see `summarize` module) as a leading
    /// system message so dropped history is not lost.
    Summarize {
        keep_last: usize,
    },
    /// Automatic, model-aware management: keep as many recent messages verbatim as
    /// fit within `headroom_frac` of the model's `window_tokens`, summarizing the
    /// rest into the running summary. No manual turn count — the split is computed
    /// from estimated token usage at send time.
    Auto {
        window_tokens: usize,
        headroom_frac: f64,
    },
}

impl Default for ContextPolicy {
    fn default() -> Self {
        ContextPolicy::LastNTurns { max_turns: 20 }
    }
}

/// Rough token estimate for a string (~4 chars/token) — avoids pulling in a
/// per-provider tokenizer. Good enough to keep the live context within a model's
/// window for `ContextPolicy::Auto`.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count() / 4 + 1
}

/// Estimated tokens for one message: its text plus a small per-message overhead.
fn message_tokens(m: &ChatMessage) -> usize {
    m.content.first_text().map(estimate_tokens).unwrap_or(0) + 4
}

/// Index where the verbatim tail begins under `ContextPolicy::Auto`: keep the
/// newest messages whose cumulative estimated tokens fit `budget`, but always keep
/// at least the last two messages (one user+assistant turn). Returns 0 when the
/// whole history fits — nothing needs summarizing.
fn auto_split_index(messages: &[ChatMessage], budget: usize) -> usize {
    let n = messages.len();
    if n <= 2 {
        return 0;
    }
    let mut total = 0usize;
    let mut keep_start = 0usize;
    for i in (0..n).rev() {
        total += message_tokens(&messages[i]);
        if total > budget {
            keep_start = i + 1;
            break;
        }
        keep_start = i;
    }
    keep_start.min(n - 2)
}

// ---- Session ----

impl Session {
    pub fn new(title: impl Into<String>, workspace: impl Into<String>) -> Self {
        let now = unix_now();
        Session {
            id: new_id(),
            title: title.into(),
            workspace: workspace.into(),
            app_id: None,
            created_at: now,
            updated_at: now,
            archived: false,
            summary: None,
            messages: Vec::new(),
        }
    }

    /// (role, text) pairs for display in a UI — user/assistant text messages only
    /// (system and tool messages, and tool-call-only turns, are skipped).
    pub fn display_messages(&self) -> Vec<(String, String)> {
        self.messages
            .iter()
            .filter_map(|m| {
                let role = match m.role {
                    ChatRole::User => "user",
                    ChatRole::Assistant => "assistant",
                    _ => return None,
                };
                let text = m.content.first_text()?.to_string();
                if text.trim().is_empty() {
                    return None;
                }
                Some((role.to_string(), text))
            })
            .collect()
    }

    /// Like `display_messages`, but each entry also carries the per-message
    /// metadata aligned by position. `meta` must be positionally parallel to
    /// `self.messages` (as returned by `store::Store::load_message_meta`); entries shorter
    /// than `messages` yield `None`. Mirrors `display_messages` (system/tool messages
    /// skipped) with one deliberate difference: an assistant message whose text is
    /// empty is still emitted when it carries persisted block metadata, so a
    /// blocks-only turn (e.g. an artifact with no trailing prose) restores its
    /// artifacts on reopen instead of being dropped with the empty text.
    pub fn display_messages_meta(
        &self,
        meta: &[Option<serde_json::Value>],
    ) -> Vec<(String, String, Option<serde_json::Value>)> {
        self.messages
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let role = match m.role {
                    ChatRole::User => "user",
                    ChatRole::Assistant => "assistant",
                    _ => return None,
                };
                let text = m.content.first_text().unwrap_or("").to_string();
                let blocks = meta.get(i).and_then(|o| o.clone());
                // Keep the entry if it has visible text OR persisted blocks to render.
                if text.trim().is_empty() && blocks.is_none() {
                    return None;
                }
                Some((role.to_string(), text, blocks))
            })
            .collect()
    }

    /// Returns the messages to send to the model: no system msgs (caller prepends),
    /// trimmed to policy.
    pub fn effective_messages(&self, policy: &ContextPolicy) -> Vec<ChatMessage> {
        match policy {
            ContextPolicy::All => self.messages.clone(),
            ContextPolicy::LastNTurns { max_turns } => trim_to_turns(&self.messages, *max_turns),
            ContextPolicy::Summarize { keep_last } => {
                let trimmed = trim_to_turns(&self.messages, *keep_last);
                // Only prepend the summary when older turns were actually dropped
                // and we have a summary to inject.
                if count_turns(&self.messages) > *keep_last
                    && let Some(summary) = self.summary.as_deref().filter(|s| !s.trim().is_empty())
                {
                    let note = format!("Summary of earlier conversation:\n{summary}");
                    let mut out = Vec::with_capacity(trimmed.len() + 1);
                    out.push(ChatMessage::system(note));
                    out.extend(trimmed);
                    return out;
                }
                trimmed
            }
            ContextPolicy::Auto {
                window_tokens,
                headroom_frac,
            } => {
                let split =
                    auto_split_index(&self.messages, auto_budget(*window_tokens, *headroom_frac));
                let tail = self.messages[split..].to_vec();
                if split > 0
                    && let Some(summary) = self.summary.as_deref().filter(|s| !s.trim().is_empty())
                {
                    let note = format!("Summary of earlier conversation:\n{summary}");
                    let mut out = Vec::with_capacity(tail.len() + 1);
                    out.push(ChatMessage::system(note));
                    out.extend(tail);
                    return out;
                }
                tail
            }
        }
    }

    /// The older messages that `ContextPolicy::Auto` would fold out of the live
    /// window (everything before the verbatim tail). Empty when the whole history
    /// fits the budget. The chat loop summarizes these before sending the turn.
    pub fn auto_older(&self, window_tokens: usize, headroom_frac: f64) -> Vec<ChatMessage> {
        let split = auto_split_index(&self.messages, auto_budget(window_tokens, headroom_frac));
        self.messages[..split].to_vec()
    }
}

/// Token budget for the verbatim tail: `headroom_frac` of the window, clamped to a
/// sane fraction so a bad setting can't drop everything or disable trimming.
fn auto_budget(window_tokens: usize, headroom_frac: f64) -> usize {
    (window_tokens as f64 * headroom_frac.clamp(0.1, 0.95)) as usize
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

/// Count conversation turns (a turn starts at each non-system `User` message).
/// System messages are excluded, matching `trim_to_turns`.
fn count_turns(messages: &[ChatMessage]) -> usize {
    messages
        .iter()
        .filter(|m| matches!(m.role, ChatRole::User))
        .count()
}

/// The older messages that `trim_to_turns(.., keep_last)` would drop: everything
/// except the last `keep_last` turns. System messages are excluded (the inverse of
/// the kept tail). Empty when there are `keep_last` turns or fewer. Used to feed the
/// summarizer the history being folded out of the live window.
pub fn messages_before_last_turns(messages: &[ChatMessage], keep_last: usize) -> Vec<ChatMessage> {
    let turns = split_into_turns(messages);
    let end = turns.len().saturating_sub(keep_last);
    turns[..end].iter().flatten().cloned().collect()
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

fn trim_to_turns(messages: &[ChatMessage], max_turns: usize) -> Vec<ChatMessage> {
    let turns = split_into_turns(messages);
    let start = turns.len().saturating_sub(max_turns);
    turns[start..].iter().flatten().cloned().collect()
}

// ---- Helpers ----

pub fn unix_now_pub() -> u64 {
    unix_now()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn new_id() -> String {
    let secs = unix_now();
    let ts = format_ts(secs);
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
    format!("{}-{}", ts, suffix)
}

fn format_ts(secs: u64) -> String {
    let tod = secs % 86400;
    let mut days = secs / 86400;
    let h = tod / 3600;
    let m = (tod % 3600) / 60;
    let s = tod % 60;

    let mut y = 1970u32;
    loop {
        let dy = if is_leap(y) { 366u64 } else { 365 };
        if days < dy {
            break;
        }
        days -= dy;
        y += 1;
    }
    let leap = is_leap(y);
    let mdays: [u64; 12] = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mo = 1u32;
    for &md in &mdays {
        if days < md {
            break;
        }
        days -= md;
        mo += 1;
    }
    let d = days + 1;
    format!("{y:04}{mo:02}{d:02}T{h:02}{m:02}{s:02}")
}

fn is_leap(y: u32) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

/// Format unix seconds as "YYYY-MM-DD HH:MM" for display.
/// System (IANA) local UTC offset in seconds, e.g. `+14400` for `+04:00`.
/// Read from the OS timezone via chrono (std exposes no local-time API).
fn local_offset_secs() -> i64 {
    chrono::Local::now().offset().local_minus_utc() as i64
}

/// Format a UTC timestamp for display in the user's **local** timezone as
/// `YYYY-MM-DD HH:MM`. A UTC-based calendar date runs a day behind local
/// wall-clock near midnight in `+offset` zones, so the model's "today",
/// finance's notion of today/this-month, and session-list timestamps all use
/// local time via this one formatter.
pub fn format_ts_display(secs: u64) -> String {
    format_ts_display_at_offset(secs, local_offset_secs())
}

/// Apply a fixed UTC offset (seconds) to a UTC epoch, then format as
/// `YYYY-MM-DD HH:MM`. Pure (offset is supplied) — unit-testable. A pre-epoch
/// result clamps to the epoch rather than wrapping.
fn format_ts_display_at_offset(secs: u64, offset_secs: i64) -> String {
    let shifted = (secs as i64 + offset_secs).max(0) as u64;
    format_epoch_ymd_hm(shifted)
}

/// Format a UTC epoch-seconds value as a naive `YYYY-MM-DD HH:MM`, with no
/// timezone shift. Pure.
fn format_epoch_ymd_hm(secs: u64) -> String {
    let tod = secs % 86400;
    let mut days = secs / 86400;
    let h = tod / 3600;
    let m = (tod % 3600) / 60;

    let mut y = 1970u32;
    loop {
        let dy = if is_leap(y) { 366u64 } else { 365 };
        if days < dy {
            break;
        }
        days -= dy;
        y += 1;
    }
    let leap = is_leap(y);
    let mdays: [u64; 12] = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mo = 1u32;
    for &md in &mdays {
        if days < md {
            break;
        }
        days -= md;
        mo += 1;
    }
    let d = days + 1;
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}")
}

/// Short single-line system-info block: OS, arch, cwd, shell, today's date.
/// Pure function — reads env/cwd/clock, mutates nothing.
/// When `cwd_override` is `Some`, uses it for the `cwd:` field; otherwise
/// falls back to `std::env::current_dir()`.
pub fn system_info(cwd_override: Option<&std::path::Path>) -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let cwd = match cwd_override {
        Some(p) => p.display().to_string(),
        None => std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "?".to_string()),
    };
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "?".to_string());
    // Date portion ("YYYY-MM-DD") of the current local-naive timestamp.
    let date: String = format_ts_display(unix_now()).chars().take(10).collect();
    format!("System: {os} {arch} · cwd: {cwd} · shell: {shell} · date: {date}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use genai::chat::ChatMessage;

    fn make_session(workspace: &str) -> Session {
        Session::new("test session", workspace)
    }

    #[test]
    fn context_policy_last_n_turns() {
        let policy = ContextPolicy::LastNTurns { max_turns: 2 };
        let mut s = make_session("/ws");
        // 3 turns: user+assistant each
        for i in 0..3u8 {
            s.messages.push(ChatMessage::user(format!("q{i}")));
            s.messages.push(ChatMessage::assistant(format!("a{i}")));
        }
        let effective = s.effective_messages(&policy);
        // Should contain only last 2 turns (4 messages)
        assert_eq!(effective.len(), 4);
        assert_eq!(effective[0].content.first_text().unwrap(), "q1");
        assert_eq!(effective[2].content.first_text().unwrap(), "q2");
    }

    #[test]
    fn context_policy_summarize_prepends_summary_and_keeps_last() {
        let policy = ContextPolicy::Summarize { keep_last: 2 };
        let mut s = make_session("/ws");
        s.summary = Some("earlier recap".to_string());
        // 4 turns: user+assistant each.
        for i in 0..4u8 {
            s.messages.push(ChatMessage::user(format!("q{i}")));
            s.messages.push(ChatMessage::assistant(format!("a{i}")));
        }
        let effective = s.effective_messages(&policy);
        // Leading system summary + last 2 turns (4 messages) = 5.
        assert_eq!(effective.len(), 5);
        assert!(matches!(effective[0].role, ChatRole::System));
        assert!(
            effective[0]
                .content
                .first_text()
                .unwrap()
                .contains("earlier recap")
        );
        assert_eq!(effective[1].content.first_text().unwrap(), "q2");
        assert_eq!(effective[3].content.first_text().unwrap(), "q3");
    }

    #[test]
    fn estimate_tokens_is_roughly_chars_over_four() {
        assert_eq!(estimate_tokens(""), 1);
        assert_eq!(estimate_tokens("abcd"), 2); // 4/4 + 1
        assert!(estimate_tokens(&"x".repeat(400)) >= 100);
    }

    #[test]
    fn context_policy_auto_summarizes_when_over_budget() {
        // window 200 @ 0.5 headroom → ~100-token budget; six ~40-char messages
        // (~15 tokens each) overflow it, so a verbatim tail + summary is produced.
        let policy = ContextPolicy::Auto {
            window_tokens: 200,
            headroom_frac: 0.5,
        };
        let mut s = make_session("/ws");
        s.summary = Some("earlier recap".to_string());
        for _ in 0..6 {
            s.messages.push(ChatMessage::user("x".repeat(40)));
            s.messages.push(ChatMessage::assistant("y".repeat(40)));
        }
        let eff = s.effective_messages(&policy);
        assert!(matches!(eff[0].role, ChatRole::System));
        assert!(
            eff[0]
                .content
                .first_text()
                .unwrap()
                .contains("earlier recap")
        );
        // Older messages were dropped from the live window → non-empty complement.
        assert!(!s.auto_older(200, 0.5).is_empty());
    }

    #[test]
    fn context_policy_auto_keeps_everything_when_it_fits() {
        let policy = ContextPolicy::Auto {
            window_tokens: 1_000_000,
            headroom_frac: 0.75,
        };
        let mut s = make_session("/ws");
        for i in 0..3u8 {
            s.messages.push(ChatMessage::user(format!("q{i}")));
            s.messages.push(ChatMessage::assistant(format!("a{i}")));
        }
        assert_eq!(s.effective_messages(&policy).len(), 6); // all verbatim
        assert!(s.auto_older(1_000_000, 0.75).is_empty());
    }

    #[test]
    fn context_policy_auto_always_keeps_a_full_last_turn() {
        // Even a tiny window keeps the most recent turn (2 messages) whole.
        let policy = ContextPolicy::Auto {
            window_tokens: 1,
            headroom_frac: 0.5,
        };
        let mut s = make_session("/ws"); // no summary set
        for i in 0..4u8 {
            s.messages.push(ChatMessage::user(format!("q{i}")));
            s.messages.push(ChatMessage::assistant(format!("a{i}")));
        }
        let eff = s.effective_messages(&policy);
        assert_eq!(eff.len(), 2);
        assert_eq!(eff[0].content.first_text().unwrap(), "q3");
        assert_eq!(eff[1].content.first_text().unwrap(), "a3");
    }

    #[test]
    fn messages_before_last_turns_returns_older_complement() {
        let mut msgs = Vec::new();
        // 4 turns: user+assistant each.
        for i in 0..4u8 {
            msgs.push(ChatMessage::user(format!("q{i}")));
            msgs.push(ChatMessage::assistant(format!("a{i}")));
        }
        // keep_last=2 → older = turns 0,1 (4 messages: q0,a0,q1,a1).
        let older = messages_before_last_turns(&msgs, 2);
        assert_eq!(older.len(), 4);
        assert_eq!(older[0].content.first_text().unwrap(), "q0");
        assert_eq!(older[3].content.first_text().unwrap(), "a1");
        // The kept tail (q2,q3) must NOT appear in the older slice.
        assert!(!older.iter().any(|m| m.content.first_text() == Some("q2")));
        // Within budget → nothing older.
        assert!(messages_before_last_turns(&msgs, 4).is_empty());
        assert!(messages_before_last_turns(&msgs, 10).is_empty());
        // System messages are excluded from the older slice.
        let mut with_sys = vec![ChatMessage::system("sys")];
        with_sys.extend(msgs.clone());
        let older_sys = messages_before_last_turns(&with_sys, 2);
        assert!(!older_sys.iter().any(|m| matches!(m.role, ChatRole::System)));
    }

    #[test]
    fn context_policy_summarize_no_summary_when_within_budget() {
        let policy = ContextPolicy::Summarize { keep_last: 5 };
        let mut s = make_session("/ws");
        s.summary = Some("earlier recap".to_string());
        // Only 2 turns — within budget, so no summary prepended.
        for i in 0..2u8 {
            s.messages.push(ChatMessage::user(format!("q{i}")));
            s.messages.push(ChatMessage::assistant(format!("a{i}")));
        }
        let effective = s.effective_messages(&policy);
        assert_eq!(effective.len(), 4);
        assert!(!matches!(effective[0].role, ChatRole::System));
    }

    #[test]
    fn auto_title_takes_first_user_message() {
        let msgs = vec![
            ChatMessage::assistant("hi"),
            ChatMessage::user("what is the capital of France?"),
        ];
        assert_eq!(auto_title(&msgs), "what is the capital of France?");
    }

    #[test]
    fn auto_title_truncates_at_60_chars() {
        let long = "a".repeat(80);
        let msgs = vec![ChatMessage::user(long)];
        assert_eq!(auto_title(&msgs).len(), 60);
    }

    #[test]
    fn display_messages_meta_aligns_and_keeps_blocks_only_turn() {
        let mut s = make_session("/ws");
        // system (skipped), user, assistant-with-text, blocks-only assistant (empty
        // text but has metadata → must be kept), trailing user.
        s.messages.push(ChatMessage::system("sys"));
        s.messages.push(ChatMessage::user("draw it"));
        s.messages.push(ChatMessage::assistant("here"));
        s.messages.push(ChatMessage::assistant(""));
        s.messages.push(ChatMessage::user("thanks"));
        let blocks = serde_json::json!({ "blocks": [{ "kind": "component" }] });
        // meta is positionally parallel to messages: only the blocks-only assistant
        // (index 3) carries metadata.
        let meta = vec![None, None, None, Some(blocks.clone()), None];
        let out = s.display_messages_meta(&meta);
        // system dropped; the empty-text assistant is kept because it has blocks.
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], ("user".into(), "draw it".into(), None));
        assert_eq!(out[1], ("assistant".into(), "here".into(), None));
        assert_eq!(out[2], ("assistant".into(), "".into(), Some(blocks)));
        assert_eq!(out[3], ("user".into(), "thanks".into(), None));
    }

    #[test]
    fn display_messages_meta_drops_empty_turn_without_blocks() {
        let mut s = make_session("/ws");
        s.messages.push(ChatMessage::user("hi"));
        s.messages.push(ChatMessage::assistant("   ")); // whitespace, no meta → dropped
        let meta = vec![None, None];
        let out = s.display_messages_meta(&meta);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "user");
    }

    #[test]
    fn local_offset_shifts_display_across_midnight() {
        // No offset: unchanged from the UTC formatter.
        assert_eq!(format_ts_display_at_offset(0, 0), "1970-01-01 00:00");
        assert_eq!(format_ts_display_at_offset(0, 3600), "1970-01-01 01:00");
        // +04:00 just before UTC midnight rolls the LOCAL date forward a day:
        // 1970-01-01 22:00 UTC (79200s) + 4h → 1970-01-02 02:00 local.
        assert_eq!(
            format_ts_display_at_offset(79200, 4 * 3600),
            "1970-01-02 02:00"
        );
        // Negative offset rolls back: 1970-01-02 02:00 UTC (93600s) - 4h → 1970-01-01 22:00.
        assert_eq!(
            format_ts_display_at_offset(93600, -4 * 3600),
            "1970-01-01 22:00"
        );
        // Pre-epoch underflow clamps to the epoch rather than wrapping.
        assert_eq!(format_ts_display_at_offset(0, -3600), "1970-01-01 00:00");
    }

    #[test]
    fn system_info_is_non_empty_and_dated() {
        let info = system_info(None);
        assert!(!info.is_empty());
        let date: String = format_ts_display(unix_now()).chars().take(10).collect();
        assert!(
            info.contains(&date),
            "info {info:?} should contain date {date}"
        );
    }

    #[test]
    fn system_info_uses_project_dir_as_cwd() {
        let info = system_info(Some(std::path::Path::new("/home/me/proj")));
        assert!(info.contains("cwd: /home/me/proj"), "got {info:?}");
    }
}
