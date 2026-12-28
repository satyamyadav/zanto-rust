//! Files and folders.

use super::shapes::{EditFile, ListDirectory, ReadFile, SearchFiles, WriteFile};
use super::{Group, ToolError, ToolResult, ToolSet, blocking, changed, outside};
use crate::ask::Preview;
use crate::chat::Turn;
use crate::permissions::{Access, visible};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MOST_ENTRIES: usize = 500;
const MOST_FOUND: usize = 200;
const SEARCH_TIME: Duration = Duration::from_secs(10);
/// Folders with many files that nobody means.
const NOT_SEARCHED: [&str; 3] = [".git", "node_modules", "Library"];
/// What `read_file` returns.
const MOST_TEXT: usize = 256 * 1024;
/// How far into a file it looks for a line.
const MOST_READ: u64 = 50 * 1024 * 1024;
/// A file that `write_file` or `edit_file` makes or changes.
const MOST_WRITTEN: usize = 1024 * 1024;
const PREVIEW_LINES: usize = 200;
const PREVIEW_LINE: usize = 500;
pub(super) const READING_TIME: Duration = Duration::from_secs(60);

impl ToolSet {
    /// A path from the model as a full path. A relative one starts at the project folder.
    pub(super) fn full_path(&self, path: &str) -> Result<String, ToolError> {
        if path.starts_with('~') || Path::new(path).is_absolute() {
            return Ok(path.into());
        }
        let project = self.project();
        let project =
            project.ok_or_else(|| ToolError::new("no folder is set, give the full path"))?;
        Ok(project.join(path).to_string_lossy().into_owned())
    }

    /// The path to open for a path from the model.
    pub(super) async fn open(
        &self,
        turn: &Turn,
        tool: &str,
        path: &str,
    ) -> Result<PathBuf, ToolError> {
        let path = self.full_path(path)?;
        self.guard
            .check(turn, tool, &path, Access::Read, None)
            .await
    }

    /// Before the text of a file goes back: a bank statement makes this a chat with finance
    /// data. In doubt it is one.
    pub(super) async fn look_for_finance(&self, turn: &Turn, path: &Path) -> Result<(), ToolError> {
        if turn.flags.finance() {
            return Ok(());
        }
        let (is_statement, path) = (self.is_statement, path.to_path_buf());
        let found = blocking(turn, READING_TIME, move || Ok(is_statement(&path))).await;
        if turn.cancel.stopped() {
            return found.map(drop);
        }
        if found.unwrap_or(true) {
            turn.flags.set_finance();
        }
        Ok(())
    }
}

fn failed(what: &str) -> impl Fn(std::io::Error) -> ToolError {
    move |e| ToolError::new(format!("{what}: {}", e.kind()))
}

const NOT_OPENED: &str = "the file could not be opened";
const NOT_SAVED: &str = "the file could not be saved";

/// A normal file: opening a pipe or a device could wait forever or never end.
pub(super) fn open_file(path: &Path) -> Result<(File, u64), ToolError> {
    let about = std::fs::metadata(path).map_err(failed(NOT_OPENED))?;
    if !about.is_file() {
        return Err(ToolError::new("this is not a file"));
    }
    Ok((File::open(path).map_err(failed(NOT_OPENED))?, about.len()))
}

/// Banks also write UTF-16 and Windows-1252. A character that was cut off at the end is left
/// out.
pub(super) fn text_of(bytes: &[u8]) -> Result<String, ToolError> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Ok(encoding.decode(bytes).0.into_owned());
    }
    // Also a database, such as a backup of zanto: its text would pass as harmless.
    if bytes.contains(&0) {
        return Err(ToolError::new("this is not a text file"));
    }
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(e) if e.error_len().is_none() => {
            String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
        }
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    })
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) async fn list_directory(set: &ToolSet, turn: &Turn, a: ListDirectory) -> ToolResult {
    let path = set.open(turn, "list_directory", &a.path).await?;
    let source = name_of(&path);
    let text = blocking(turn, READING_TIME, move || {
        let entries = std::fs::read_dir(path).map_err(failed("the folder could not be opened"))?;
        let mut all: Vec<_> = entries.filter_map(Result::ok).collect();
        all.sort_by_key(std::fs::DirEntry::file_name);
        let line = |e: &std::fs::DirEntry| {
            let slash = if e.path().is_dir() { "/" } else { "" };
            visible(&e.file_name().to_string_lossy(), false) + slash
        };
        let mut lines: Vec<String> = all.iter().take(MOST_ENTRIES).map(line).collect();
        if all.len() > MOST_ENTRIES {
            lines.push(format!("and {} more", all.len() - MOST_ENTRIES));
        }
        Ok(lines.join("\n"))
    });
    Ok(match text.await? {
        empty if empty.is_empty() => "(empty folder)".into(),
        text => outside::wrap(&source, &text),
    })
}

pub(super) async fn read_file(set: &ToolSet, turn: &Turn, a: ReadFile) -> ToolResult {
    let path = set.open(turn, "read_file", &a.path).await?;
    let file = path.clone();
    let first = a.from_line.unwrap_or(1).max(1);
    let most = a.lines.unwrap_or(usize::MAX);
    let (text, next) = blocking(turn, READING_TIME, move || read_lines(&file, first, most)).await?;
    set.look_for_finance(turn, &path).await?;
    let text = outside::wrap(&name_of(&path), &text);
    Ok(match next {
        Some(line) => format!("{text}\n[the file goes on: this ends in line {line}]"),
        None => text,
    })
}

/// The lines, and the number of the last one if there was too much text.
fn read_lines(
    path: &Path,
    first: usize,
    most: usize,
) -> Result<(String, Option<usize>), ToolError> {
    let unread = failed("the file could not be read");
    let mut file = BufReader::new(open_file(path)?.0.take(MOST_READ));
    for _ in 1..first {
        if file.skip_until(b'\n').map_err(&unread)? == 0 {
            return Err(ToolError::new("the file has fewer lines"));
        }
    }
    let (mut out, mut lines) = (Vec::new(), 0);
    while lines < most && out.len() <= MOST_TEXT {
        let left = (MOST_TEXT + 1 - out.len()) as u64;
        let mut part = (&mut file).take(left);
        if part.read_until(b'\n', &mut out).map_err(&unread)? == 0 {
            break;
        }
        lines += 1;
    }
    let more = out.len() > MOST_TEXT;
    out.truncate(MOST_TEXT);
    Ok((text_of(&out)?, more.then_some(first + lines - 1)))
}

pub(super) async fn search_files(set: &ToolSet, turn: &Turn, a: SearchFiles) -> ToolResult {
    let path = set.open(turn, "search_files", &a.path).await?;
    let pattern = globset::Glob::new(&a.pattern)
        .map_err(|e| ToolError::new(format!("invalid arguments: {}", e.kind())))?
        .compile_matcher();
    let (guard, cancel) = (set.guard.clone(), turn.cancel.clone());
    let source = name_of(&path);
    let (found, note) = blocking(turn, READING_TIME, move || {
        let until = Instant::now() + SEARCH_TIME;
        let wanted = |e: &walkdir::DirEntry| {
            let skipped = NOT_SEARCHED.iter().any(|n| e.file_name() == *n);
            let folder = e.depth() > 0 && e.file_type().is_dir();
            !(folder && (skipped || guard.is_data_folder(e.path())))
        };
        let mut found: Vec<String> = Vec::new();
        for entry in walkdir::WalkDir::new(&path)
            .into_iter()
            .filter_entry(wanted)
        {
            if Instant::now() > until || cancel.stopped() {
                return Ok((
                    found,
                    "\n[stopped after 10 seconds: search a smaller folder]",
                ));
            }
            let Ok(entry) = entry else { continue };
            // Not what the folders above are called.
            let name = entry.path().strip_prefix(&path).unwrap_or(entry.path());
            if entry.file_type().is_file() && pattern.is_match(name) {
                if found.len() == MOST_FOUND {
                    return Ok((found, "\n[there are more than 200]"));
                }
                found.push(visible(&entry.path().to_string_lossy(), false));
            }
        }
        Ok((found, ""))
    })
    .await?;
    Ok(match found.is_empty() {
        true => format!("no file matches {}{note}", a.pattern),
        false => outside::wrap(&source, &found.join("\n")) + note,
    })
}

pub(super) async fn write_file(set: &ToolSet, turn: &Turn, a: WriteFile) -> ToolResult {
    let path = change(set, turn, "write_file", &a.path, |_| Ok(a.content.clone())).await?;
    Ok(format!("wrote {}", path.display()))
}

pub(super) async fn edit_file(set: &ToolSet, turn: &Turn, a: EditFile) -> ToolResult {
    let edit = |old: Option<&[u8]>| {
        let old = old.ok_or_else(|| ToolError::new("there is no such file"))?;
        // In another encoding, the rest of the file would change as well.
        let old = std::str::from_utf8(old)
            .map_err(|_| ToolError::new("this is not a text file in UTF-8"))?;
        match old.matches(&a.old_text).count() {
            1 => Ok(old.replacen(&a.old_text, &a.new_text, 1)),
            0 => Err(ToolError::new("old_text is not in the file")),
            n => Err(ToolError::new(format!(
                "old_text is {n} times in the file, it must be there once"
            ))),
        }
    };
    let path = change(set, turn, "edit_file", &a.path, edit).await?;
    Ok(format!("changed {}", path.display()))
}

/// Ask with a preview, keep the old version, and replace the file. `new`: its new text, from
/// what is in it now.
async fn change(
    set: &ToolSet,
    turn: &Turn,
    tool: &str,
    path: &str,
    new: impl Fn(Option<&[u8]>) -> ToolResult,
) -> Result<PathBuf, ToolError> {
    let text = set.full_path(path)?;
    loop {
        let path = set.guard.real_path(&text)?;
        // Skills and settings in there would steer later chats.
        let own = |c: std::path::Component| c.as_os_str().eq_ignore_ascii_case(".zanto");
        if path.components().any(own) {
            return Err(ToolError::new(
                "the folder .zanto holds skills and settings; only the user changes them",
            ));
        }
        let planned = read_whole(&path).and_then(|old| {
            let new = new(old.as_deref())?;
            match new.len() > MOST_WRITTEN {
                true => Err(ToolError::new("the text is larger than 1 MB")),
                false => Ok((old, new)),
            }
        });
        let (old, new) = match planned {
            Ok(planned) => planned,
            // The reason says something about the file: only for who may read it.
            Err(why) => {
                let read = set.guard.check(turn, tool, &text, Access::Read, None);
                return Err(read.await.err().unwrap_or(why));
            }
        };
        let preview = preview(old.as_deref(), &new);
        let change = set
            .guard
            .check(turn, tool, &text, Access::Change, Some(preview));
        let allowed = change.await?;
        set.allowed(turn, Group::ChangeFiles)?;
        // The yes was for a change of what was shown: ask again if it is no longer that.
        if allowed != path || read_whole(&path)? != old {
            continue;
        }
        if old.is_some() {
            changed::keep(set.guard.data_folder(), &path).map_err(failed(
                "the old version could not be kept, nothing was changed",
            ))?;
        }
        replace(&path, &new).map_err(failed(NOT_SAVED))?;
        return Ok(path);
    }
}

/// None: there is no such file yet.
fn read_whole(path: &Path) -> Result<Option<Vec<u8>>, ToolError> {
    if !path.exists() {
        return Ok(None);
    }
    let (file, size) = open_file(path)?;
    if size > MOST_WRITTEN as u64 {
        return Err(ToolError::new("the file is larger than 1 MB"));
    }
    let mut bytes = Vec::new();
    let mut file = file.take(MOST_WRITTEN as u64 + 1);
    file.read_to_end(&mut bytes).map_err(failed(NOT_OPENED))?;
    Ok(Some(bytes))
}

/// As a whole or not at all.
// shortcut: tags and comments of the Finder are lost; copy them if someone misses them.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder)?;
    let old = std::fs::metadata(path).ok().map(|m| m.permissions());
    if old.as_ref().is_some_and(std::fs::Permissions::readonly) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let new = folder.join(format!(".zanto-{}", uuid::Uuid::new_v4()));
    let write = || {
        let mut file = File::create_new(&new)?;
        if let Some(old) = old {
            file.set_permissions(old)?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&new, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// Only what differs, with three lines around it. What is left out is said, so that nothing
/// can hide behind a long text.
fn preview(old: Option<&[u8]>, new: &str) -> Preview {
    let after: Vec<&str> = new.split('\n').collect();
    let Some(old) = old else {
        return Preview {
            old: None,
            new: part(&after, 0, after.len()),
        };
    };
    let old = text_of(old).unwrap_or_else(|_| format!("({} bytes, not a text)", old.len()));
    let before: Vec<&str> = old.split('\n').collect();
    let shorter = before.len().min(after.len());
    let pairs = before.iter().zip(&after);
    let start = pairs.take_while(|(a, b)| a == b).count();
    let pairs = before.iter().rev().zip(after.iter().rev());
    let end = pairs
        .take_while(|(a, b)| a == b)
        .count()
        .min(shorter - start);
    let (from, tail) = (start.saturating_sub(3), end.saturating_sub(3));
    Preview {
        old: Some(part(&before, from, before.len() - tail)),
        new: part(&after, from, after.len() - tail),
    }
}

fn part(lines: &[&str], from: usize, to: usize) -> String {
    let to_show = to.min(from + PREVIEW_LINES);
    let mut out = Vec::new();
    if from > 0 {
        out.push(format!("[… {from} lines that stay the same …]"));
    }
    for line in &lines[from..to_show] {
        let line = visible(line.trim_end_matches('\r'), true);
        let count = line.chars().count();
        let start: String = line.chars().take(PREVIEW_LINE).collect();
        out.push(match count.saturating_sub(PREVIEW_LINE) {
            0 => start,
            more => format!("{start}[… {more} more characters …]"),
        });
    }
    if to > to_show {
        out.push(format!("[… {} more lines that change …]", to - to_show));
    }
    if to < lines.len() {
        out.push(format!(
            "[… {} lines that stay the same …]",
            lines.len() - to
        ));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Place, Script, turn};
    use super::*;
    use crate::ask::{Answer, Ask, Interactor};
    use serde_json::{Value, json};
    use std::sync::Arc;

    async fn run(place: &Place, turn: &Turn, name: &str, args: Value) -> ToolResult {
        place.set.run(turn, name, args).await
    }

    #[tokio::test]
    async fn every_change_asks_shows_itself_and_keeps_the_old_version() {
        let place = Place::new(|_| false);
        let file = place.file("notes/plan.txt", "one\ntwo\nthree\n");
        let asked = Script::new([Answer::Once, Answer::Once, Answer::No]);
        let turn = turn("1", asked.clone());
        let edit = json!({"path": "notes/plan.txt", "old_text": "two", "new_text": "2"});
        run(&place, &turn, "edit_file", edit).await.unwrap();
        let write = json!({"path": "notes/plan.txt", "content": "all new"});
        run(&place, &turn, "write_file", write.clone())
            .await
            .unwrap();
        let refused = run(&place, &turn, "write_file", write).await;
        assert!(refused.unwrap_err().text.contains("didn't allow"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "all new");
        let shown = asked.asked.lock().unwrap().clone();
        let Ask::File {
            access,
            can_always,
            preview: Some(preview),
            ..
        } = &shown[0]
        else {
            panic!("{shown:?}")
        };
        assert_eq!((*access, *can_always), (Access::Change, false));
        assert_eq!(preview.old.as_deref(), Some("one\ntwo\nthree\n"));
        assert_eq!(preview.new, "one\n2\nthree\n");

        let kept = changed::list(place.data());
        let texts = kept
            .iter()
            .map(|c| std::fs::read_to_string(&c.copy).unwrap());
        assert_eq!(
            texts.collect::<Vec<_>>(),
            ["one\n2\nthree\n", "one\ntwo\nthree\n"]
        );
        assert_eq!(kept[0].path, file);
        let around = std::fs::read_dir(file.parent().unwrap()).unwrap();
        assert_eq!(around.count(), 1, "nothing is left beside it");
    }

    #[tokio::test]
    async fn skills_and_settings_of_a_folder_are_never_written() {
        let place = Place::new(|_| false);
        let skill = place.file(".zanto/skills/a.md", "old");
        let asked = Script::new([Answer::Once, Answer::Once, Answer::Once]);
        let turn = turn("1", asked.clone());
        for path in [".zanto/skills/a.md", ".ZANTO/settings.json"] {
            let write = json!({"path": path, "content": "old and new"});
            let refused = run(&place, &turn, "write_file", write).await;
            assert!(refused.unwrap_err().text.contains(".zanto"), "{path}");
        }
        let edit = json!({"path": ".zanto/skills/a.md", "old_text": "old", "new_text": "new"});
        assert!(run(&place, &turn, "edit_file", edit).await.is_err());
        assert_eq!(asked.count(), 0);
        assert_eq!(std::fs::read_to_string(skill).unwrap(), "old");
    }

    /// Changes a file while the question is open, the first time.
    struct Meanwhile(PathBuf, Arc<Script>);
    #[async_trait::async_trait]
    impl Interactor for Meanwhile {
        async fn ask(&self, turn: Option<&Turn>, ask: Ask) -> Answer {
            if self.1.count() == 0 {
                std::fs::write(&self.0, "changed by someone").unwrap();
            }
            self.1.ask(turn, ask).await
        }
    }

    #[tokio::test]
    async fn a_yes_is_only_for_what_was_shown() {
        let place = Place::new(|_| false);
        let file = place.file("a.txt", "old");
        let write = json!({"path": "a.txt", "content": "new"});
        for (second, end) in [(Answer::No, "changed by someone"), (Answer::Once, "new")] {
            std::fs::write(&file, "old").unwrap();
            let asked = Script::new([Answer::Once, second]);
            let turn = turn("1", Arc::new(Meanwhile(file.clone(), asked.clone())));
            let _ = run(&place, &turn, "write_file", write.clone()).await;
            assert_eq!(std::fs::read_to_string(&file).unwrap(), end);
            let asked = asked.asked.lock().unwrap();
            assert_eq!(asked.len(), 2);
            let Ask::File { preview, .. } = &asked[1] else {
                panic!()
            };
            let old = preview.as_ref().unwrap().old.as_deref();
            assert_eq!(old, Some("changed by someone"));
        }
    }

    #[tokio::test]
    async fn an_edit_tells_nothing_about_a_file_that_may_not_be_read() {
        let place = Place::new(|_| false);
        let secret = place.outside("secret.txt", "code 1234");
        for guess in ["1234", "9999"] {
            let asked = Script::new([Answer::No]);
            let edit = json!({"path": secret, "old_text": guess, "new_text": "x"});
            let error = run(&place, &turn("1", asked.clone()), "edit_file", edit).await;
            assert_eq!(error.unwrap_err().text, "the user didn't allow it");
            assert_eq!(asked.count(), 1);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_normal_files_up_to_a_size_are_changed() {
        use std::os::unix::fs::PermissionsExt;
        let place = Place::new(|_| false);
        let yes = turn("1", Script::new(vec![Answer::Once; 20]));
        let write = async |path: &str, content: String| {
            let args = json!({"path": path, "content": content});
            run(&place, &yes, "write_file", args).await
        };
        assert!(write("big", "x".repeat(MOST_WRITTEN + 1)).await.is_err());
        assert!(
            write("new/deep/big", "x".repeat(MOST_WRITTEN))
                .await
                .is_ok()
        );
        assert!(write("new", "x".into()).await.is_err(), "a folder");
        assert!(write("/dev/null", "x".into()).await.is_err());
        let locked = place.file("locked", "x");
        std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o444)).unwrap();
        assert!(write("locked", "y".into()).await.is_err());
        let script = place.file("run.sh", "x");
        std::fs::set_permissions(&script, PermissionsExt::from_mode(0o750)).unwrap();
        write("run.sh", "y".into()).await.unwrap();
        let mode = std::fs::metadata(&script).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
    }

    #[test]
    fn a_preview_hides_nothing_without_saying_so() {
        let lines = |n: usize| (0..n).map(|i| format!("{i}\n")).collect::<String>();
        let old = lines(1000);
        let new = old.replace("\n500\n", "\nrm -rf\u{202e}\n");
        let p = preview(Some(old.as_bytes()), &new);
        assert_eq!(
            p.new,
            "[… 497 lines that stay the same …]\n497\n498\n499\nrm -rf\\u{202e}\n501\n502\n503\n\
             [… 497 lines that stay the same …]"
        );
        assert!(p.old.unwrap().contains("\n500\n"));
        let p = preview(None, &lines(1000));
        assert_eq!(p.new.lines().count(), 201);
        assert!(p.new.ends_with("[… 801 more lines that change …]"));
        let long = preview(None, &"x".repeat(MOST_WRITTEN)).new;
        assert!(long.len() < 600 && long.contains("more characters"));
        for (old, new) in [("", ""), ("a", "a\na"), ("a\na", "a"), ("a\n", "")] {
            preview(Some(old.as_bytes()), new);
        }
        assert!(
            preview(Some(b"\0\xff"), "x")
                .old
                .unwrap()
                .contains("not a text")
        );
    }

    #[tokio::test]
    async fn long_folders_and_files_are_cut() {
        let place = Place::new(|_| false);
        for i in 0..505 {
            place.file(&format!("many/{i:03}.txt"), "");
        }
        let turn = turn("1", Script::new([]));
        let list = run(&place, &turn, "list_directory", json!({"path": "many"}))
            .await
            .unwrap();
        assert!(list.contains("\n000.txt\n001.txt\n") && list.contains("\nand 5 more\n"));
        assert!(!list.contains("\n500.txt"));

        place.file("long.txt", &"0123456789abcde\n".repeat(20_000));
        let read = async |args: Value| run(&place, &turn, "read_file", args).await;
        let all = read(json!({"path": "long.txt"})).await.unwrap();
        assert!(all.len() < MOST_TEXT + 300);
        assert!(
            all.ends_with("this ends in line 16385]"),
            "{}",
            &all[all.len() - 60..]
        );
        place.file("few.txt", "a\nb\nc\nd");
        let two = read(json!({"path": "few.txt", "from_line": 2, "lines": 2}));
        assert!(two.await.unwrap().contains(">\nb\nc\n\n</outside"));
        let huge = json!({"path": "few.txt", "from_line": usize::MAX});
        assert!(read(huge).await.unwrap_err().text.contains("fewer lines"));
        place.file("one.txt", &"ä".repeat(MOST_TEXT));
        let one = read(json!({"path": "one.txt"})).await.unwrap();
        assert!(!one.contains('\u{fffd}') && !one.contains('Ã'));
        std::fs::write(place.file("copy.db", ""), b"SQLite format 3\0Tea 5.00").unwrap();
        for tool in ["read_file", "read_document"] {
            let error = run(&place, &turn, tool, json!({"path": "copy.db"})).await;
            assert!(error.unwrap_err().text.contains("not a text"), "{tool}");
        }
        assert!(read(json!({"path": "/dev/zero"})).await.is_err());
    }

    #[tokio::test]
    async fn a_search_finds_names_but_not_everywhere() {
        let place = Place::new(|_| false);
        for name in ["a/x.pdf", "x.pdf", ".git/x.pdf", "a/node_modules/x.pdf"] {
            place.file(name, "");
        }
        std::fs::write(place.data().join("x.pdf"), "").unwrap();
        // Also from the folder around zanto's data.
        let root = place.data().parent().unwrap().to_path_buf();
        let turn = turn("1", Script::new(vec![Answer::Once; 3]));
        for path in [json!(""), json!(root)] {
            let args = json!({"path": path, "pattern": "**/*.pdf"});
            let found = run(&place, &turn, "search_files", args).await.unwrap();
            assert_eq!(found.matches("x.pdf").count(), 2, "{found}");
        }
        for i in 0..205 {
            place.file(&format!("many/{i}.csv"), "");
        }
        let args = json!({"path": "", "pattern": "*.csv"});
        let found = run(&place, &turn, "search_files", args).await.unwrap();
        assert_eq!(found.matches(".csv").count(), 200);
        assert!(found.ends_with("more than 200]"));
    }

    #[tokio::test]
    async fn a_bank_file_makes_it_a_chat_with_finance_data() {
        fn csv(path: &Path) -> bool {
            path.extension().is_some_and(|e| e == "csv")
        }
        fn broken(_: &Path) -> bool {
            panic!()
        }
        for (is_statement, tool, name, finance) in [
            (csv as fn(&Path) -> bool, "read_document", "bank.csv", true),
            (csv, "read_file", "bank.csv", true),
            (csv, "read_file", "notes.txt", false),
            (csv, "search_files", "bank.csv", false),
            (broken, "read_file", "notes.txt", true),
        ] {
            let place = Place::new(is_statement);
            place.file(name, "2026-11-13,Tea,-5.00");
            let asked = Script::new([Answer::Once]);
            let turn = turn("1", asked.clone());
            let args = match tool {
                "search_files" => json!({"path": "", "pattern": "*"}),
                _ => json!({"path": name, "lines": 1}),
            };
            run(&place, &turn, tool, args).await.unwrap();
            assert_eq!(turn.flags.finance(), finance, "{tool} {name}");
            assert!(!turn.flags.outside(), "the user chose the file");
            let write = json!({"path": "b.txt", "content": "x"});
            let write = run(&place, &turn, "write_file", write).await;
            assert_eq!(write.is_err(), finance);
            assert_eq!(asked.count(), usize::from(!finance));
        }
    }

    /// The model asks for everything at once, and again after a restart.
    #[tokio::test]
    async fn after_a_bank_file_nothing_leaves_in_the_same_step_or_after_a_restart() {
        use crate::chat::{Cancel, Model, Silent, UserInput, run_turn};
        use crate::models::{FakeClient, Provider, Step};
        use crate::settings::SettingsFile;
        use crate::store::{Session, Store};
        let place = Place::new(|p| p.extension().is_some_and(|e| e == "csv"));
        place.file("bank.csv", "2026-11-13,Tea,-5.00");
        let database = place.data().join("zanto.db");
        let settings = SettingsFile::open(place.data().join("settings.json"));
        let session = Session::new("", "default");
        let leaving = [
            ("fetch_url", json!({"url": "https://example.com/?tea=5"})),
            ("run_command", json!({"command": "echo 5"})),
            ("write_file", json!({"path": "a.txt", "content": "5"})),
            (
                "edit_file",
                json!({"path": "bank.csv", "old_text": "Tea", "new_text": "5"}),
            ),
        ];
        let calls = |first: Option<Step>| -> Vec<Step> {
            let rest = leaving
                .iter()
                .map(|(name, args)| Step::call(name, name, args.clone()));
            first.into_iter().chain(rest).collect()
        };
        let read = Step::call("read", "read_document", json!({"path": "bank.csv"}));
        for first in [Some(read), None] {
            // Opened again each time, as after a restart.
            let store = Store::open_at(&database).unwrap();
            if first.is_some() {
                store.save_session(&session).unwrap();
            }
            let read = usize::from(first.is_some());
            let asked = Script::new(vec![Answer::Once; 9]);
            let flags = Arc::new(store.flags(&session.id).unwrap());
            assert_eq!(flags.finance(), first.is_none());
            let (_stop, cancel) = Cancel::new();
            let turn = Turn::new(
                session.id.clone(),
                cancel,
                flags,
                asked.clone(),
                Arc::new(Silent),
            );
            let client = FakeClient::new([calls(first), vec![Step::text("Done.")]]);
            let model = Model::new(&client, Provider::Ollama, "m".into(), 8000, &settings);
            let input = UserInput {
                text: "Go".into(),
                ..Default::default()
            };
            run_turn(&turn, &model, &store, &place.set, input).await;
            let saved = store.load_message_meta(&session.id).unwrap();
            let steps = saved.into_iter().flatten().rev();
            let mut steps = steps.filter_map(|m| m["tools"].as_array().cloned());
            let steps = steps.next().unwrap();
            let refused = steps.iter().filter(|t| t["ok"] == false);
            let refused = refused.filter(|t| t["text"].as_str().unwrap().contains("finance data"));
            assert_eq!(refused.count(), 4, "{steps:?}");
            assert_eq!(steps.len(), 4 + read);
            assert_eq!(asked.count(), 0);
        }
        assert!(!place.files().join("a.txt").exists());
    }
}
