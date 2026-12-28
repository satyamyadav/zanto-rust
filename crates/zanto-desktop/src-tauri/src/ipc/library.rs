//! Saved items and pictures (spec 05).

use super::base::Base;
use super::files::Picked;
use super::{changed, Area};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Once;
use tauri::{AppHandle, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use zanto_core::chat::BlockOrigin;
use zanto_core::data::Query;
use zanto_core::library::{self, Item, New};
use zanto_core::store::{Store, StoreError};

fn text(e: StoreError) -> String {
    match e {
        StoreError::NotFound(_) => "This item doesn't exist any more.".into(),
        e => e.to_string(),
    }
}

/// The documents and pinned cards of a beta move in, once.
fn take_over(base: &Base, store: &Store) {
    let Ok(data) = base.data() else { return };
    let pinned: Vec<Value> = data
        .query("pinned_artifacts", &Query::default())
        .map(|rows| rows.into_iter().map(|r| r.data).collect())
        .unwrap_or_default();
    if let Err(e) = library::take_over(store, base.settings.folder(), &pinned) {
        eprintln!("{e}");
    }
}

/// `{items: LibraryItem[], total}`
#[tauri::command]
pub async fn list_library(
    base: State<'_, Base>,
    search: Option<String>,
    kind: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    let store = base.chats()?;
    take_over(&base, store);
    let (items, total) = store
        .list_items(search.as_deref(), kind.as_deref(), offset, limit)
        .map_err(text)?;
    Ok(json!({ "items": items, "total": total }))
}

/// `LibraryItem & {content}`
#[tauri::command]
pub async fn read_library(base: State<'_, Base>, id: i64) -> Result<Value, String> {
    let (item, content) = base.chats()?.read_item(id).map_err(text)?;
    let mut all = json!(item);
    all["content"] = content;
    Ok(all)
}

/// `LibraryItem`. "app" as `origin` counts only for a card that is in that chat.
// The window's arguments, as `ui/ipc.ts` names them.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn save_library<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    title: String,
    kind: String,
    content: Value,
    chat_id: Option<String>,
    origin: BlockOrigin,
    as_of: Option<String>,
) -> Result<Item, String> {
    let store = base.chats()?;
    let item = save(store, title, kind, content, chat_id, origin, as_of)?;
    changed(&app, Area::Library);
    Ok(item)
}

/// What a chat has seen goes with the item. Without a chat nobody knows: both count.
fn save(
    store: &Store,
    title: String,
    kind: String,
    content: Value,
    chat_id: Option<String>,
    origin: BlockOrigin,
    as_of: Option<String>,
) -> Result<Item, String> {
    let flags = chat_id.as_deref().and_then(|id| store.flags(id).ok());
    let card = match (&chat_id, origin) {
        (Some(chat), BlockOrigin::App) => store.app_card(chat, &content).map_err(text)?,
        _ => None,
    };
    let mut new = New {
        title,
        kind,
        content,
        chat_id,
        origin: BlockOrigin::Assistant,
        as_of,
        has_finance: flags.as_ref().is_none_or(|f| f.finance()),
        from_web: flags.as_ref().is_none_or(|f| f.outside()),
    };
    if let Some(card) = card {
        let (kind, content) = library::as_saved(&card).ok_or("This card can't be saved.")?;
        (new.kind, new.content) = (kind, content);
        new.origin = BlockOrigin::App;
        new.as_of = card.as_of.or(new.as_of);
        new.has_finance |= card.has_finance;
    }
    store.save_item(new)
}

#[tauri::command]
pub async fn rename_library<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    id: i64,
    title: String,
) -> Result<(), String> {
    base.chats()?.rename_item(id, &title).map_err(text)?;
    changed(&app, Area::Library);
    Ok(())
}

#[tauri::command]
pub async fn delete_library<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    id: i64,
) -> Result<(), String> {
    base.chats()?.trash_item(id).map_err(text)?;
    changed(&app, Area::Library);
    Ok(())
}

#[tauri::command]
pub async fn restore_library<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    id: i64,
) -> Result<(), String> {
    base.chats()?.restore_item(id).map_err(text)?;
    changed(&app, Area::Library);
    Ok(())
}

/// A title as a file name: no folders, and nothing hidden.
fn file_name(title: &str, ending: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(100)
        .collect();
    let name = name.trim_start_matches(['.', ' ']).trim_end();
    let name = if name.is_empty() { "Untitled" } else { name };
    format!("{name}.{ending}")
}

/// `{path}`, or null if the user closed the dialog.
#[tauri::command]
pub async fn export_library<R: Runtime>(
    window: WebviewWindow<R>,
    base: State<'_, Base>,
    id: i64,
) -> Result<Value, String> {
    let (item, content) = base.chats()?.read_item(id).map_err(text)?;
    let (ending, bytes) = library::export(&item.kind, &content, item.has_finance)?;
    let chosen = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(file_name(&item.title, ending))
        .blocking_save_file()
        .and_then(|p| p.into_path().ok());
    let Some(path) = chosen else {
        return Ok(Value::Null);
    };
    std::fs::write(&path, bytes).map_err(|e| format!("The file could not be saved: {e}"))?;
    Ok(json!({ "path": path }))
}

/// A picture the user chose for the assistant.
fn picture_file(picked: &Picked, path: &Path) -> Result<Value, String> {
    picked.check_attached(path)?;
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    let mime = match ending.to_str().unwrap_or_default() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        _ => return Err("This isn't a picture.".into()),
    };
    let failed = |_| "The picture could not be opened.".to_string();
    let file = std::fs::File::open(path).map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err("This isn't a picture.".into());
    }
    let mut bytes = Vec::new();
    file.take(library::MOST_PICTURE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() > library::MOST_PICTURE {
        return Err("This picture is larger than 20 MB.".into());
    }
    Ok(json!({"mime": mime, "data": library::base64_of(&bytes)}))
}

/// `Picture`: a stored one, or a picked file.
#[tauri::command]
pub async fn read_picture(
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    file_id: Option<i64>,
    path: Option<PathBuf>,
) -> Result<Value, String> {
    if let Some(path) = path {
        return picture_file(&picked, &path);
    }
    let id = file_id.ok_or("No picture was named.")?;
    let found = base.chats()?.picture(id).map_err(text)?;
    let (mime, data) = found.ok_or("This picture was not found.")?;
    Ok(json!({"mime": mime, "data": data}))
}

/// `{fileId}`. `data`: base64.
#[tauri::command]
pub async fn save_picture(
    base: State<'_, Base>,
    mime: String,
    data: String,
) -> Result<Value, String> {
    let store = base.chats()?;
    // Pictures that were never sent go when the next one comes after a start.
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let now = zanto_core::time::unix_now() as i64;
        if let Err(e) = store.drop_unsent_pictures(now) {
            eprintln!("{e}");
        }
    });
    Ok(json!({ "fileId": store.save_picture(&mime, &data)? }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zanto_core::chat::{Block, BlockKind, MessageMeta};

    #[test]
    fn only_a_card_that_zanto_made_counts_as_one_of_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(&dir.path().join("zanto.db")).unwrap();
        let session = zanto_core::store::Session::new("", "default");
        store.save_session(&session).unwrap();
        let data = json!({"currency": "EUR", "income": 10, "spent": 4, "net": 6,
            "previous": null, "categories": []});
        let card = Block {
            kind: BlockKind::MonthSummary,
            title: "May".into(),
            data: data.clone(),
            origin: BlockOrigin::App,
            as_of: Some("2026-05-31".into()),
            has_finance: true,
            side: false,
        };
        let meta = MessageMeta {
            blocks: vec![card],
            ..Default::default()
        };
        let message =
            serde_json::from_value(json!({"role": "Assistant", "content": [{"Text": "x"}]}));
        store
            .append(&session.id, &message.unwrap(), Some(&json!(meta)))
            .unwrap();
        let app = |content: Value| {
            let chat = Some(session.id.clone());
            let kind = "table".to_string();
            save(
                &store,
                "May".into(),
                kind,
                content,
                chat,
                BlockOrigin::App,
                None,
            )
        };
        let saved = app(data).unwrap();
        assert_eq!(saved.origin, BlockOrigin::App);
        assert_eq!(saved.as_of.as_deref(), Some("2026-05-31"));
        assert!(saved.has_finance);
        let own = json!({"columns": [{"key": "a", "label": "A"}], "rows": []});
        assert_eq!(app(own).unwrap().origin, BlockOrigin::Assistant);
    }

    #[test]
    fn a_title_cant_leave_the_folder_and_only_chosen_pictures_are_read() {
        assert_eq!(file_name("../../a/b", "md"), "-..-a-b.md");
        assert_eq!(file_name(" . ", "csv"), "Untitled.csv");
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("a.png");
        std::fs::write(&picture, "x").unwrap();
        let picked = Picked::default();
        assert!(picture_file(&picked, &picture).is_err());
        picked
            .add(vec![picture.clone()], super::super::files::Purpose::Attach)
            .unwrap();
        assert_eq!(
            picture_file(&picked, &picture).unwrap()["mime"],
            "image/png"
        );
    }
}
