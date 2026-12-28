//! Skills (spec 04, section 7). An id is `own:<name>` or `folder:<name>`.

use super::base::Base;
use super::{changed, Area};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Once;
use tauri::{AppHandle, Runtime, State};
use zanto_core::context::{list_skills_in, skill_dir, validate_skill_name, SkillScope};
use zanto_core::settings::Settings;

const MOST_NAME: usize = 60;
const MOST_TEXT: usize = 20_000;
/// Where a deleted skill waits for Undo, inside its folder of skills.
const DELETED: &str = ".deleted";

/// The project folder, if the user said yes to it.
fn trusted(s: &Settings) -> Option<&Path> {
    let folder = s.project_folder.as_ref()?;
    (folder.trusted == Some(true)).then_some(folder.path.as_path())
}

struct Place {
    scope: SkillScope,
    place: &'static str,
    dir: PathBuf,
}

/// Where skills are: yours, and those of a trusted project folder.
fn places(s: &Settings) -> Vec<Place> {
    let folder = trusted(s);
    [(SkillScope::Global, "own"), (SkillScope::Project, "folder")]
        .into_iter()
        .filter_map(|(scope, place)| {
            let dir = skill_dir(scope, folder)?;
            Some(Place { scope, place, dir })
        })
        .collect()
}

/// The place and the file of an id. The name can't leave the folder.
fn found(s: &Settings, id: &str) -> Result<(Place, String, PathBuf), String> {
    let gone = || "This skill doesn't exist any more.".to_string();
    let (kind, name) = id.split_once(':').ok_or_else(gone)?;
    validate_skill_name(name)?;
    let place = places(s)
        .into_iter()
        .find(|p| p.place == kind)
        .ok_or_else(gone)?;
    let file = place.dir.join(format!("{name}.md"));
    Ok((place, name.into(), file))
}

fn version(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// The text, only of a plain file: a link could lead anywhere.
fn read_plain(file: &Path) -> Result<String, String> {
    let plain = std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
    if !plain {
        return Err("This skill doesn't exist any more.".into());
    }
    std::fs::read_to_string(file).map_err(|e| format!("The skill could not be read: {e}"))
}

fn list(s: &Settings) -> Vec<Value> {
    let folder = trusted(s);
    let all = places(s).into_iter().flat_map(|p| {
        list_skills_in(p.scope, folder).into_iter().map(move |k| {
            json!({"id": format!("{}:{}", p.place, k.name), "name": k.name, "place": p.place,
                   "path": p.dir.join(format!("{}.md", k.name))})
        })
    });
    all.collect()
}

fn read(s: &Settings, id: &str) -> Result<Value, String> {
    let (place, name, file) = found(s, id)?;
    let text = read_plain(&file)?;
    Ok(
        json!({"id": id, "name": name, "place": place.place, "path": file,
              "version": version(&text), "text": text}),
    )
}

/// What was written: the new id and version. `changedOutside`: nothing was written.
fn write(
    s: &Settings,
    id: Option<&str>,
    name: &str,
    text: &str,
    expected: Option<&str>,
) -> Result<Value, String> {
    let name = name.trim();
    validate_skill_name(name)?;
    if name.chars().count() > MOST_NAME {
        return Err(format!("A name has at most {MOST_NAME} characters."));
    }
    if text.chars().count() > MOST_TEXT {
        return Err("A skill has at most 20,000 characters.".into());
    }
    let old = id.map(|id| found(s, id).map(|f| (id, f))).transpose()?;
    let kind = old.as_ref().map_or("own", |(_, (p, ..))| p.place);
    let new_id = format!("{kind}:{name}");
    let (place, _, file) = found(s, &new_id)?;
    let failed = |e: std::io::Error| format!("The skill could not be saved: {e}");
    let renamed = old.as_ref().is_some_and(|(_, (_, n, _))| n != name);
    // "Report" and "report" are one file on a Mac.
    let same_file = old
        .as_ref()
        .is_some_and(|(_, (_, n, _))| n.to_lowercase() == name.to_lowercase());
    if (old.is_none() || renamed) && !same_file && file.symlink_metadata().is_ok() {
        return Err("There is already a skill with this name.".into());
    }
    if let Some((id, (_, _, before))) = &old {
        let now = version(&read_plain(before)?);
        if expected != Some(now.as_str()) {
            return Ok(json!({"id": id, "version": now, "changedOutside": true}));
        }
        if renamed {
            std::fs::rename(before, &file).map_err(failed)?;
        }
    }
    std::fs::create_dir_all(&place.dir).map_err(failed)?;
    if file.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err("This skill is a link to another file. zanto doesn't change it.".into());
    }
    std::fs::write(&file, text).map_err(failed)?;
    Ok(json!({"id": new_id, "version": version(text), "changedOutside": false}))
}

fn deleted(file: &Path) -> Option<PathBuf> {
    Some(file.parent()?.join(DELETED).join(file.file_name()?))
}

fn delete(s: &Settings, id: &str) -> Result<(), String> {
    let (_, _, file) = found(s, id)?;
    read_plain(&file)?;
    let to = deleted(&file).ok_or("This skill has no folder.")?;
    let failed = |e: std::io::Error| format!("The skill could not be deleted: {e}");
    std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(failed)?;
    std::fs::rename(&file, to).map_err(failed)
}

fn restore(s: &Settings, id: &str) -> Result<(), String> {
    let (_, _, file) = found(s, id)?;
    if file.symlink_metadata().is_ok() {
        return Err("There is already a skill with this name.".into());
    }
    let from = deleted(&file).ok_or("This skill has no folder.")?;
    std::fs::rename(from, file).map_err(|e| format!("The skill could not be brought back: {e}"))
}

/// What was deleted before this start is gone for good.
fn forget_deleted(s: &Settings) {
    for p in places(s) {
        let _ = std::fs::remove_dir_all(p.dir.join(DELETED));
    }
}

/// `Skill[]`
#[tauri::command]
pub async fn list_skills(base: State<'_, Base>) -> Result<Vec<Value>, String> {
    static FIRST: Once = Once::new();
    let settings = base.settings.get();
    FIRST.call_once(|| forget_deleted(&settings));
    Ok(list(&settings))
}

/// `SkillText`
#[tauri::command]
pub async fn read_skill(base: State<'_, Base>, id: String) -> Result<Value, String> {
    read(&base.settings.get(), &id)
}

/// `id`: null for a new one. `version`: of the text that was edited; if the file has another
/// one by now, nothing is written and `changedOutside` is true.
#[tauri::command]
pub async fn write_skill<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    id: Option<String>,
    name: String,
    text: String,
    version: Option<String>,
) -> Result<Value, String> {
    let settings = base.settings.get();
    let done = write(&settings, id.as_deref(), &name, &text, version.as_deref())?;
    // A new name: the chats that use it go along.
    let new = done["id"].as_str().unwrap_or_default();
    if let Some(old) = id.as_deref().filter(|old| *old != new) {
        base.chats()?
            .rename_skill(old, new)
            .map_err(|e| e.to_string())?;
        if settings.last_skill.as_deref() == Some(old) {
            base.settings.update(|s| s.last_skill = Some(new.into()))?;
        }
        changed(&app, Area::Chats);
    }
    Ok(done)
}

#[tauri::command]
pub async fn delete_skill(base: State<'_, Base>, id: String) -> Result<(), String> {
    delete(&base.settings.get(), &id)
}

#[tauri::command]
pub async fn restore_skill(base: State<'_, Base>, id: String) -> Result<(), String> {
    restore(&base.settings.get(), &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zanto_core::settings::ProjectFolder;

    /// Only a project folder: "own" skills live in the data folder of the test run.
    fn house(trusted: Option<bool>) -> (Settings, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.project_folder = Some(ProjectFolder {
            path: dir.path().into(),
            trusted,
        });
        (s, dir)
    }

    #[test]
    fn a_folder_without_a_yes_lists_and_reads_nothing() {
        let (s, dir) = house(None);
        let skills = dir.path().join(".zanto/skills");
        std::fs::create_dir_all(&skills).unwrap();
        std::fs::write(skills.join("Tax.md"), "secret").unwrap();
        assert!(!list(&s).iter().any(|k| k["place"] == "folder"));
        assert!(read(&s, "folder:Tax").is_err());
    }

    #[test]
    fn write_change_rename_delete_and_bring_back() {
        let (s, _dir) = house(Some(true));
        let new = write(&s, Some("folder:x"), "x", "a", None);
        assert!(new.is_err(), "it isn't there");
        let (_, _, file) = found(&s, "folder:Report").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "one").unwrap();
        let v = read(&s, "folder:Report").unwrap()["version"].clone();
        let v = v.as_str().unwrap();

        std::fs::write(&file, "changed elsewhere").unwrap();
        let late = write(&s, Some("folder:Report"), "Report", "mine", Some(v)).unwrap();
        assert_eq!(late["changedOutside"], true);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed elsewhere");

        let v = late["version"].as_str().unwrap();
        let renamed = write(&s, Some("folder:Report"), "Monthly", "two", Some(v)).unwrap();
        assert_eq!(renamed["id"], "folder:Monthly");
        assert!(!file.exists());

        delete(&s, "folder:Monthly").unwrap();
        assert!(read(&s, "folder:Monthly").is_err());
        assert!(!list(&s).iter().any(|k| k["name"] == "Monthly"));
        restore(&s, "folder:Monthly").unwrap();
        assert_eq!(read(&s, "folder:Monthly").unwrap()["text"], "two");
    }

    #[test]
    fn a_name_never_leaves_the_folder_and_links_are_not_followed() {
        let (s, dir) = house(Some(true));
        for id in [
            "folder:../x",
            "folder:a/b",
            "folder:.hidden",
            "other:x",
            "x",
        ] {
            assert!(read(&s, id).is_err(), "{id}");
        }
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "private").unwrap();
        let skills = dir.path().join(".zanto/skills");
        std::fs::create_dir_all(&skills).unwrap();
        std::os::unix::fs::symlink(&outside, skills.join("Link.md")).unwrap();
        assert!(read(&s, "folder:Link").is_err());
        assert!(write(&s, None, &"n".repeat(61), "", None).is_err());
        assert!(write(&s, None, "ok", &"t".repeat(20_001), None).is_err());
    }
}
