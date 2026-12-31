//! Cards and saved items (spec 05).

use super::shapes::{ListSaved, Place, ReadSaved, SaveDocument, Show, ShowKind};
use super::{ToolError, ToolResult, ToolSet, outside};
use crate::chat::{Block, BlockKind, BlockOrigin, Turn};
use crate::library::{self, New};
use crate::store::Store;
use serde_json::{Value, json};

/// Characters of a saved item that go back to the model.
const MOST_READ: usize = 100_000;
const MOST_LISTED: usize = 50;

fn open(set: &ToolSet) -> Result<Store, ToolError> {
    let database = std::env::var_os("ZANTO_DB")
        .map(Into::into)
        .unwrap_or_else(|| set.guard.data_folder().join("zanto.db"));
    Store::open_at(&database).map_err(|_| ToolError::new("the Library can't be opened"))
}

/// The text of an attached document as it goes into the message: at most `most` characters,
/// marked as outside text. Also what the user is told if not all of it went.
pub(crate) async fn attached(
    set: &ToolSet,
    turn: &Turn,
    path: &str,
    shared_statement: bool,
    most: usize,
) -> (String, Option<String>, usize) {
    let (path, is_statement) = (std::path::PathBuf::from(path), set.is_statement);
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let file = path.clone();
    let read = super::blocking(turn, super::files::READING_TIME, move || {
        // A statement goes only if the user chose so.
        if !shared_statement && is_statement(&file) {
            return Err(ToolError::new("it is a bank statement and was not shared"));
        }
        super::docs::read_document::read(&file)
    })
    .await;
    let all = match read {
        Ok(all) => all,
        Err(e) => return (format!("[{name} was not read: {}]", e.text), None, 0),
    };
    let sent: String = all.chars().take(most).collect();
    let used = sent.chars().count();
    let mut text = outside::wrap(&name, &sent);
    if sent.len() == all.len() {
        return (text, None, used);
    }
    text.push_str(&format!(
        "\n[the document goes on: read_document, from = {used}]"
    ));
    let pages = |t: &str| t.lines().filter(|l| l.starts_with("# Page ")).count();
    let note = match pages(&all) {
        0 | 1 => format!("zanto sent only the start of {name}."),
        total => format!(
            "zanto sent the first {} of {total} pages of {name}.",
            pages(&sent)
        ),
    };
    (text, Some(note), used)
}

/// Some models send the data as JSON in a text.
fn parsed(kind: ShowKind, data: Value) -> Value {
    if matches!(kind, ShowKind::Text | ShowKind::Html) {
        return data;
    }
    match data.as_str().and_then(|s| serde_json::from_str(s).ok()) {
        Some(parsed) => parsed,
        None => data,
    }
}

fn checked(kind: ShowKind, title: &str, data: Value) -> Result<(String, Value), ToolError> {
    if title.trim().is_empty() {
        return Err(ToolError::new("a title is needed"));
    }
    let name = library::kind_name(BlockKind::from(kind));
    let data = parsed(kind, data);
    library::check(&name, &data).map_err(ToolError::new)?;
    Ok((name, data))
}

pub(super) async fn show(_: &ToolSet, turn: &Turn, a: Show) -> ToolResult {
    let numbers = matches!(a.kind, ShowKind::Chart | ShowKind::Table | ShowKind::Metric);
    if numbers && turn.drawn() {
        return Err(ToolError::new("zanto already drew it"));
    }
    let (_, data) = checked(a.kind, &a.title, a.data)?;
    turn.show(Block {
        kind: a.kind.into(),
        title: a.title,
        data,
        origin: BlockOrigin::Assistant,
        as_of: None,
        has_finance: turn.flags.finance(),
        side: a.place == Some(Place::Side),
    });
    Ok("shown".into())
}

pub(super) async fn save_document(set: &ToolSet, turn: &Turn, a: SaveDocument) -> ToolResult {
    let (kind, content) = checked(a.kind, &a.title, a.content)?;
    let item = open(set)?
        .save_item(New {
            title: a.title,
            kind,
            content,
            chat_id: Some(turn.chat_id.clone()),
            origin: BlockOrigin::Assistant,
            as_of: None,
            has_finance: turn.flags.finance(),
            from_web: turn.flags.outside(),
        })
        .map_err(ToolError::new)?;
    Ok(format!(
        "Saved to the Library as \"{}\" (id {})",
        item.title, item.id
    ))
}

/// Before anything of an item goes to the model, its titles too.
fn mark(turn: &Turn, has_finance: bool, from_web: bool) {
    if has_finance {
        turn.flags.set_finance();
    }
    if from_web {
        turn.flags.set_outside();
    }
}

pub(super) async fn list_saved(set: &ToolSet, turn: &Turn, a: ListSaved) -> ToolResult {
    let (items, total) = open(set)?
        .list_items(a.search.as_deref(), None, 0, MOST_LISTED)
        .map_err(|_| ToolError::new("the Library can't be read"))?;
    let rows: Vec<Value> = items
        .iter()
        .map(|i| {
            mark(turn, i.has_finance, i.from_web);
            json!({"id": i.id, "title": i.title, "kind": i.kind})
        })
        .collect();
    let text = outside::wrap("Library", &json!(rows).to_string());
    Ok(format!("{text}\n{total} found"))
}

pub(super) async fn read_saved(set: &ToolSet, turn: &Turn, a: ReadSaved) -> ToolResult {
    let (item, content) = open(set)?
        .read_item(a.id)
        .map_err(|_| ToolError::new("there is no saved item with this id"))?;
    if item.kind == "image" {
        return Err(ToolError::new("this is a picture, it has no text to read"));
    }
    mark(turn, item.has_finance, item.from_web);
    let text = match content {
        Value::String(text) => text,
        data => data.to_string(),
    };
    let text: String = text.chars().take(MOST_READ).collect();
    Ok(outside::wrap(&item.title, &text))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Place, Script, turn};
    use serde_json::json;

    #[tokio::test]
    async fn a_saved_item_carries_what_its_chat_had_seen() {
        let place = Place::new(|_| false);
        let one = turn("1", Script::new([]));
        one.flags.set_finance();
        let save = json!({"title": "Plan", "kind": "list", "content": {"items": ["rent"]}});
        let said = place.set.run(&one, "save_document", save).await.unwrap();
        assert!(said.contains("\"Plan\" (id 1)"), "{said}");

        let two = turn("2", Script::new([]));
        let read = place
            .set
            .run(&two, "read_saved", json!({"id": 1}))
            .await
            .unwrap();
        assert!(read.starts_with("<outside") && read.contains("rent"));
        assert!(two.flags.finance() && !two.flags.outside());
    }

    #[tokio::test]
    async fn show_draws_no_numbers_after_the_app_did() {
        let place = Place::new(|_| false);
        let turn = turn("1", Script::new([]));
        turn.set_drawn();
        for kind in ["chart", "table", "metric"] {
            let args = json!({"kind": kind, "title": "x", "data": {}});
            let refused = place.set.run(&turn, "show", args).await.unwrap_err();
            assert_eq!(refused.text, "zanto already drew it");
        }
        let list = json!({"kind": "list", "title": "x", "data": {"items": []}});
        place.set.run(&turn, "show", list).await.unwrap();
    }

    #[tokio::test]
    async fn show_makes_no_app_card_and_says_what_is_wrong() {
        let place = Place::new(|_| false);
        let turn = turn("1", Script::new([]));
        let run = async |args| place.set.run(&turn, "show", args).await;
        for kind in ["month_summary", "transactions", "change"] {
            assert!(
                run(json!({"kind": kind, "title": "x", "data": {}}))
                    .await
                    .is_err()
            );
        }
        let wrong = run(json!({"kind": "chart", "title": "x", "data": {"type": "radar"}})).await;
        assert!(wrong.unwrap_err().text.contains("line, bar"));
        let data = json!({"kind": "list", "title": "x", "data": "{\"items\":[\"a\"]}"});
        assert_eq!(run(data).await.unwrap(), "shown");
        let cards = turn.take_shown();
        assert_eq!(cards[0].origin, crate::chat::BlockOrigin::Assistant);
    }
}
