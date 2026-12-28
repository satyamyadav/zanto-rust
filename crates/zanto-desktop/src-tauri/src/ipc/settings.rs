//! Settings of the assistant (spec 02 section 7, 04 section 6, 01 section 3.1b).
//! Each command changes one part and answers with `Settings` of `ipc.ts` (`base::for_window`).
//! A key goes only to the keychain: never into the file, an answer, an error or a log.

use super::base::{for_window, Base};
use super::{changed, chats, Area};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_dialog::DialogExt;
use zanto_core::address;
use zanto_core::context::{list_skills_in, SkillScope};
use zanto_core::keys;
use zanto_core::models::Provider;
use zanto_core::settings::{
    project_settings, ContextFolder, ProjectFolder, Settings, SettingsFile, Tuning,
};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderUse {
    /// The assistant may read it.
    Read,
    Project,
    Context,
}

fn save<R: Runtime>(
    app: &AppHandle<R>,
    file: &SettingsFile,
    change: impl FnOnce(&mut Settings),
) -> Result<Value, String> {
    let now = file.update(change)?;
    changed(app, Area::Settings);
    Ok(for_window(&now))
}

fn assistant(s: &mut Settings, on: bool, provider: Option<Provider>, model: Option<String>) {
    s.assistant.on = on;
    s.assistant.provider = provider.or(s.assistant.provider);
    s.assistant.model = model.or(s.assistant.model.take());
}

/// Refuses an empty model.
#[tauri::command]
pub async fn set_assistant<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    on: bool,
    provider: Option<Provider>,
    model: Option<String>,
) -> Result<Value, String> {
    let model = model.map(|m| m.trim().to_string());
    if model.as_deref() == Some("") {
        return Err("Choose a model first.".into());
    }
    let mut after = base.settings.get();
    assistant(&mut after, on, provider, model.clone());
    if on && after.model().is_none() {
        return Err("Choose where the assistant runs first.".into());
    }
    let now = save(&app, &base.settings, |s| assistant(s, on, provider, model))?;
    if !on {
        chats::stop_all();
    }
    Ok(now)
}

#[tauri::command]
pub async fn set_tuning<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    tuning: Tuning,
) -> Result<Value, String> {
    check_tuning(&tuning)?;
    save(&app, &base.settings, |s| s.tuning = tuning)
}

fn check_tuning(t: &Tuning) -> Result<(), String> {
    let outside = |v: Option<f64>, max| v.is_some_and(|v| !(0.0..=max).contains(&v));
    if outside(t.temperature, 2.0) {
        return Err("Temperature is between 0 and 2.".into());
    }
    if outside(t.top_p, 1.0) {
        return Err("Top-p is between 0 and 1.".into());
    }
    if t.max_tokens == Some(0) {
        return Err("The longest answer must be at least 1.".into());
    }
    Ok(())
}

/// Empty: the usual address.
fn address(typed: &str) -> Result<Option<String>, String> {
    match typed.trim() {
        "" => Ok(None),
        typed => address::check(typed).map(Some),
    }
}

/// Whether the own server's key is to be deleted: it belongs to the address that it was
/// saved with.
fn provider_options(
    s: &mut Settings,
    provider: Provider,
    new_address: Option<Option<String>>,
    window: Option<usize>,
    finance_consent: Option<bool>,
    no_tools: Option<Vec<String>>,
) -> bool {
    let o = s.providers.entry(provider).or_default();
    let (mut moved, mut forget) = (false, false);
    if let Some(new) = new_address {
        moved = o.address != new;
        o.address = new;
    }
    if moved && provider == Provider::Server {
        forget = std::mem::take(&mut o.key_saved);
        o.no_tools.clear();
    }
    if let Some(no_tools) = no_tools {
        o.no_tools = no_tools;
    }
    if let Some(window) = window {
        // 0: the usual one.
        o.window = (window > 0).then(|| window.clamp(4096, 131_072));
    }
    // Ask again before finance data goes there (02 section 6). Also on this Mac: a model
    // there may run on Ollama's servers.
    if moved {
        s.finance_consent.retain(|p| *p != provider);
    }
    if let Some(allowed) = finance_consent {
        s.finance_consent.retain(|p| *p != provider);
        if allowed {
            s.finance_consent.push(provider);
        }
    }
    forget
}

/// Change only what is given. `finance_consent`: whether finance data may be sent there.
/// `no_tools`: models of the own server that can't use tools.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the names of the command
pub async fn set_provider_options<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    provider: Provider,
    address: Option<String>,
    window: Option<usize>,
    finance_consent: Option<bool>,
    no_tools: Option<Vec<String>>,
) -> Result<Value, String> {
    let new = address.as_deref().map(self::address).transpose()?;
    let mut forget = false;
    let now = save(&app, &base.settings, |s| {
        forget = provider_options(s, provider, new, window, finance_consent, no_tools)
    })?;
    if forget {
        keys::clear(provider)?;
    }
    Ok(now)
}

/// Into the keychain first: only then the settings say "Saved".
fn store_key(
    file: &SettingsFile,
    provider: Provider,
    key: &str,
    keychain: impl FnOnce(Provider, &str) -> Result<(), String>,
) -> Result<Settings, String> {
    let key = key.trim();
    if provider == Provider::Ollama {
        return Err("This one needs no key.".into());
    }
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err("Paste the whole key, without spaces.".into());
    }
    if provider == Provider::Server {
        let address = file.get().options(provider).address;
        let address = address.ok_or("Set up the address of your server first.")?;
        keychain(provider, &keys::bound(&address, key))?;
    } else {
        keychain(provider, key)?;
    }
    file.update(|s| s.providers.entry(provider).or_default().key_saved = true)
}

#[tauri::command]
pub async fn set_key<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    provider: Provider,
    key: String,
) -> Result<Value, String> {
    let now = store_key(&base.settings, provider, &key, keys::save)?;
    changed(&app, Area::Settings);
    Ok(for_window(&now))
}

#[tauri::command]
pub async fn clear_key<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    provider: Provider,
) -> Result<Value, String> {
    keys::clear(provider)?;
    save(&app, &base.settings, |s| {
        s.providers.entry(provider).or_default().key_saved = false;
    })
}

/// Too much to be read without asking: the whole disk, the home folder, or zanto's own data.
fn too_wide(path: &Path, data: &Path, home: Option<&Path>) -> bool {
    let data = std::fs::canonicalize(data).unwrap_or_else(|_| data.into());
    [Path::new("/"), Path::new("/Users"), Path::new("/Volumes")].contains(&path)
        || home == Some(path)
        || data.starts_with(path)
}

fn add_folder(s: &mut Settings, purpose: FolderUse, path: PathBuf) {
    match purpose {
        FolderUse::Read => {
            if !s.folders.contains(&path) {
                s.folders.push(path);
            }
        }
        FolderUse::Project => {
            s.project_folder = Some(ProjectFolder {
                path,
                trusted: None,
            });
        }
        FolderUse::Context => {
            if !s.context_folders.iter().any(|c| c.path == path) {
                s.context_folders.push(ContextFolder { path, on: true });
            }
        }
    }
}

/// The only way to add a folder: the user chooses it in the system dialog.
#[tauri::command]
pub async fn pick_folder<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    purpose: FolderUse,
) -> Result<Value, String> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(for_window(&base.settings.get()));
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    let path = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
    if too_wide(&path, &base.folder, std::env::home_dir().as_deref()) {
        return Err("This folder holds too much. Choose a folder inside it.".into());
    }
    save(&app, &base.settings, |s| add_folder(s, purpose, path))
}

/// Can only take folders and sites away.
#[tauri::command]
pub async fn set_folders<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    folders: Vec<PathBuf>,
    sites: Vec<String>,
) -> Result<Value, String> {
    save(&app, &base.settings, |s| {
        s.folders.retain(|f| folders.contains(f));
        s.sites.retain(|x| sites.contains(x));
    })
}

/// Change only what is given. `context_folders` can be switched and taken away, not added.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the names of the command
pub async fn set_advanced<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    commands_enabled: Option<bool>,
    show_context: Option<bool>,
    notifications: Option<bool>,
    context_folders: Option<Vec<ContextFolder>>,
    remove_project_folder: Option<bool>,
) -> Result<Value, String> {
    save(&app, &base.settings, |s| {
        s.commands_enabled = commands_enabled.unwrap_or(s.commands_enabled);
        s.show_context = show_context.unwrap_or(s.show_context);
        s.notifications = notifications.unwrap_or(s.notifications);
        if let Some(wanted) = context_folders {
            switch_context(s, &wanted);
        }
        if remove_project_folder == Some(true) {
            s.project_folder = None;
        }
    })
}

fn switch_context(s: &mut Settings, wanted: &[ContextFolder]) {
    s.context_folders.retain_mut(|have| {
        let found = wanted.iter().find(|w| w.path == have.path);
        have.on = found.map_or(have.on, |w| w.on);
        found.is_some()
    });
}

/// What the chosen folder would bring, for the question. `ignored`: lines of its settings
/// that are never taken from a folder.
fn content(folder: &Path) -> Option<Value> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let found = list_skills_in(SkillScope::Project, Some(folder));
    // The texts, so that the question can show them before the yes.
    let texts: Vec<&str> = found.iter().map(|s| s.body.as_str()).collect();
    let skills: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
    let (used, ignored) = project_settings(folder);
    let mut settings = Vec::new();
    if used.model.is_some() {
        settings.push("model");
    }
    if used.tuning.is_some() {
        settings.push("answer settings");
    }
    if used.skill.is_some() {
        settings.push("chosen skill");
    }
    if skills.is_empty() && settings.is_empty() && ignored == 0 {
        return None;
    }
    Some(
        json!({"name": name, "skills": skills, "texts": texts, "settings": settings,
                "ignored": ignored}),
    )
}

/// null: no project folder, or nothing in it.
#[tauri::command]
pub async fn read_project_folder(base: State<'_, Base>) -> Result<Option<Value>, String> {
    let folder = base.settings.get().project_folder;
    Ok(folder.and_then(|f| content(&f.path)))
}

/// The answer to "Use the skills and settings in House?"
#[tauri::command]
pub async fn trust_project_folder<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    trusted: bool,
) -> Result<Value, String> {
    save(&app, &base.settings, |s| {
        if let Some(folder) = &mut s.project_folder {
            folder.trusted = Some(trusted);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> (SettingsFile, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (SettingsFile::open(dir.path().join("settings.json")), dir)
    }

    #[test]
    fn a_key_goes_to_the_keychain_and_nowhere_else() {
        let (file, dir) = file();
        let mut kept = None;
        let now = store_key(&file, Provider::OpenAI, " test-key-123 ", |_, k| {
            kept = Some(k.to_string());
            Ok(())
        })
        .unwrap();
        assert_eq!(kept.as_deref(), Some("test-key-123"));
        assert!(now.options(Provider::OpenAI).key_saved);
        let written = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!written.contains("test-key-123"));
        assert!(!for_window(&now).to_string().contains("test-key-123"));
    }

    #[test]
    fn a_key_that_could_not_be_saved_is_not_called_saved() {
        let (file, _dir) = file();
        let no = |_: Provider, _: &str| Err("locked".to_string());
        assert!(store_key(&file, Provider::Gemini, "k", no).is_err());
        assert!(!file.get().options(Provider::Gemini).key_saved);
        let never = |_: Provider, _: &str| -> Result<(), String> { panic!("not reached") };
        assert!(store_key(&file, Provider::Gemini, "  ", never).is_err());
        assert!(store_key(&file, Provider::Ollama, "k", never).is_err());
    }

    #[test]
    fn a_new_ollama_address_elsewhere_loses_the_consent() {
        let mut s = Settings::default();
        s.finance_consent = vec![Provider::Ollama, Provider::OpenAI];
        let set = |s: &mut Settings, a: &str| {
            provider_options(
                s,
                Provider::Ollama,
                Some(address(a).unwrap()),
                None,
                None,
                None,
            )
        };
        set(&mut s, "http://192.168.1.5:11434");
        assert_eq!(s.finance_consent, vec![Provider::OpenAI]);
        provider_options(&mut s, Provider::Ollama, None, Some(10), Some(true), None);
        assert_eq!(s.options(Provider::Ollama).window, Some(4096));
        assert_eq!(s.finance_consent.len(), 2);
        set(&mut s, "");
        assert_eq!(s.options(Provider::Ollama).address, None);
        assert!(address("ollama.local").is_err() && address("http://").is_err());
    }

    #[test]
    fn another_server_address_loses_the_yes_and_the_key() {
        let server = Provider::Server;
        let mut s = Settings::default();
        let set = |s: &mut Settings, a: &str, yes| {
            let new = Some(address(a).unwrap());
            provider_options(s, server, new, None, yes, None)
        };
        assert!(!set(&mut s, "https://a.example/v1", Some(true)));
        s.providers.entry(server).or_default().key_saved = true;
        s.providers.entry(server).or_default().no_tools = vec!["m".into()];
        // The same one, written with a "/" at the end.
        assert!(!set(&mut s, "https://a.example/v1/", None));
        assert_eq!(s.finance_consent, [server]);
        assert!(set(&mut s, "https://b.example/v1", None));
        assert!(s.finance_consent.is_empty());
        let now = s.options(server);
        assert!(!now.key_saved && now.no_tools.is_empty());
        assert!(address("http://b.example").is_err());
    }

    /// A yes for one address must not come back for an online model behind another one.
    #[test]
    fn a_yes_doesnt_survive_a_move_to_this_mac() {
        for provider in [Provider::Server, Provider::Ollama] {
            let mut s = Settings::default();
            let set = |s: &mut Settings, a: &str, yes| {
                provider_options(s, provider, Some(address(a).unwrap()), None, yes, None);
            };
            set(&mut s, "https://a.example", Some(true));
            set(&mut s, "http://localhost:11434", None);
            assert!(s.finance_consent.is_empty(), "{provider:?}");
        }
    }

    #[test]
    fn a_server_key_goes_to_the_keychain_and_nowhere_else() {
        let (file, dir) = file();
        let mut kept = None;
        let never = |_: Provider, _: &str| -> Result<(), String> { panic!("not reached") };
        assert!(store_key(&file, Provider::Server, "k", never).is_err());
        let at = |s: &mut Settings| {
            s.providers.entry(Provider::Server).or_default().address =
                Some("https://a.example".into());
        };
        file.update(at).unwrap();
        let now = store_key(&file, Provider::Server, "server-key-1", |p, k| {
            kept = Some((p, k.to_string()));
            Ok(())
        })
        .unwrap();
        let bound = keys::bound("https://a.example", "server-key-1");
        assert_eq!(kept, Some((Provider::Server, bound)));
        let written = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!written.contains("server-key-1"));
        assert!(!for_window(&now).to_string().contains("server-key-1"));
    }

    #[test]
    fn folders_that_hold_too_much_are_refused() {
        let data = Path::new("/Users/sam/Library/Application Support/zanto");
        let home = Some(Path::new("/Users/sam"));
        for wide in [
            "/",
            "/Users",
            "/Volumes",
            "/Users/sam",
            "/Users/sam/Library",
        ] {
            assert!(too_wide(Path::new(wide), data, home), "{wide}");
        }
        assert!(!too_wide(Path::new("/Users/sam/Documents"), data, home));
    }

    #[test]
    fn context_folders_can_be_switched_and_removed_but_not_added() {
        let mut s = Settings::default();
        add_folder(&mut s, FolderUse::Context, "/a".into());
        add_folder(&mut s, FolderUse::Context, "/b".into());
        let folder = |p: &str, on| ContextFolder { path: p.into(), on };
        switch_context(&mut s, &[folder("/a", false), folder("/new", true)]);
        assert_eq!(s.context_folders, vec![folder("/a", false)]);
    }

    #[test]
    fn a_setting_out_of_range_is_refused() {
        let t = |t: Tuning| check_tuning(&t).is_err();
        assert!(t(Tuning {
            temperature: Some(3.0),
            ..Default::default()
        }));
        assert!(t(Tuning {
            top_p: Some(f64::NAN),
            ..Default::default()
        }));
        assert!(t(Tuning {
            max_tokens: Some(0),
            ..Default::default()
        }));
        assert!(!t(Tuning::default()));
    }
}
