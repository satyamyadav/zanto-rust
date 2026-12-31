mod apps;
mod assistant;
mod interaction;
mod ipc;
mod scan;

/// For `examples/statement_check.rs`.
pub use apps::finance::{compare as compare_statement, describe as describe_statement};

use apps::finance::FinanceApp;
use assistant::AppTools;
use ipc::{base::Base, files::Picked};
use std::sync::Arc;
use tauri::{Builder, DragDropEvent, Manager, RunEvent, Runtime, Window, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = Builder::default()
        // single-instance MUST be registered first: a relaunch routes through this
        // callback, which surfaces and focuses the existing main window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }));
    #[cfg(feature = "e2e")]
    let builder = with_test_server(builder);
    let builder = builder
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let folder = zanto_core::settings::data_dir().ok_or("no home folder")?;
            let database = zanto_core::store::db_path().ok_or("no home folder")?;
            let base = Base::new(&folder, database);
            // The window asks `start_state` whether it worked.
            base.start();
            app.manage(base);
            assistant::connect(app.handle().clone());
            // scripts/e2e.sh can't drag a file onto the window: this one counts as dropped, and
            // the test may tell the window about it.
            #[cfg(feature = "e2e")]
            if let Some(file) = std::env::var_os("ZANTO_E2E_DROPPED") {
                app.state::<Picked>().drop_event(&[file.into()]);
                app.add_capability(
                    r#"{"identifier":"e2e-drop","windows":["main"],"permissions":["core:event:allow-emit"]}"#,
                )?;
            }
            Ok(())
        });
    with_commands(builder)
        .build(tauri::generate_context!())
        .expect("error while running zanto desktop")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                interaction::on_exit(app);
            }
        });
}

/// The WebDriver server of `scripts/e2e.sh`. It opens a port only if it is told which one.
#[cfg(feature = "e2e")]
fn with_test_server<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    let port = std::env::var("TAURI_WEBDRIVER_PORT").ok();
    match port.and_then(|p| p.parse().ok()).filter(|p| *p != 0) {
        Some(port) => builder.plugin(tauri_plugin_wdio_webdriver::init_with_port(port)),
        None => builder,
    }
}

fn with_commands<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .manage(FinanceApp::default())
        .manage(Picked::default())
        .plugin(interaction::init())
        .manage(Arc::new(AppTools))
        .on_window_event(window_event)
        .invoke_handler(tauri::generate_handler![
            ipc::base::start_state,
            ipc::base::start_empty,
            ipc::base::reset_settings,
            ipc::base::close_old_data_notice,
            ipc::base::get_settings,
            ipc::base::set_look,
            ipc::base::about,
            ipc::base::check_update,
            ipc::backup::make_backup,
            ipc::backup::inspect_backup,
            ipc::backup::restore_backup,
            ipc::backup::list_copies,
            ipc::backup::delete_copy,
            ipc::backup::delete_everything,
            ipc::files::pick_files,
            ipc::files::accept_dropped,
            ipc::files::open_url,
            ipc::files::open_ollama,
            ipc::files::show_in_finder,
            ipc::finance::finance_query,
            ipc::finance::finance_action,
            ipc::finance::preview_statement,
            ipc::finance::import_statement,
            ipc::finance::cancel_scan,
            ipc::finance::finance_export,
            ipc::files::list_files,
            ipc::files::open_path,
            ipc::files::which_exist,
            ipc::files::load_remote_image,
            ipc::files::list_changed_files,
            ipc::chats::send_message,
            ipc::chats::retry_turn,
            ipc::chats::stop_turn,
            ipc::chats::list_chats,
            ipc::chats::read_chat,
            ipc::chats::update_chat,
            ipc::chats::delete_chat,
            ipc::chats::restore_chat,
            ipc::models::list_models,
            ipc::models::test_model,
            ipc::models::pull_model,
            ipc::models::cancel_pull,
            ipc::settings::set_assistant,
            ipc::settings::set_tuning,
            ipc::settings::set_provider_options,
            ipc::settings::set_key,
            ipc::settings::clear_key,
            ipc::settings::pick_folder,
            ipc::settings::set_folders,
            ipc::settings::set_advanced,
            ipc::settings::read_project_folder,
            ipc::settings::trust_project_folder,
            ipc::skills::list_skills,
            ipc::skills::read_skill,
            ipc::skills::write_skill,
            ipc::skills::delete_skill,
            ipc::skills::restore_skill,
            ipc::library::list_library,
            ipc::library::read_library,
            ipc::library::save_library,
            ipc::library::rename_library,
            ipc::library::delete_library,
            ipc::library::restore_library,
            ipc::library::export_library,
            ipc::library::read_picture,
            ipc::library::save_picture,
            interaction::answer,
            assistant::suggest_categories,
        ])
}

fn window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
        window.state::<Picked>().drop_event(paths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{sync::mpsc, time::Duration};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::{ipc::CallbackFn, webview::InvokeRequest, Listener, WebviewWindowBuilder};

    /// The commands as the window calls them, with names and arguments in JSON.
    #[test]
    fn the_window_can_call_the_commands() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("zanto.db");
        // Something else is in its place for now.
        std::fs::create_dir(&database).unwrap();
        let app = with_commands(mock_builder())
            .manage(Base::new(dir.path(), database.clone()))
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let call = |cmd: &str, args: Value| -> Result<Value, Value> {
            let request = InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: args.into(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            };
            get_ipc_response(&window, request).map(|a| a.deserialize().unwrap())
        };
        let (send, events) = mpsc::channel();
        app.listen_any("data_changed", move |e| {
            send.send(e.payload().to_string()).unwrap()
        });

        let told = || events.recv_timeout(Duration::from_secs(5)).unwrap();

        // Without data nothing of finance works, but the look does.
        let accounts = || call("finance_query", json!({"name": "accounts", "args": {}}));
        assert_eq!(call("start_state", json!({})).unwrap()["state"], "locked");
        assert_eq!(accounts(), Err(json!("Your data isn't open yet.")));
        let look = call("set_look", json!({"theme": "dark", "hideAmounts": true})).unwrap();
        assert_eq!(look, call("get_settings", json!({})).unwrap());
        let expected = json!({"theme": "dark", "density": "normal", "hideAmounts": true,
            "lastBackup": null, "remindBackup": true, "sites": [], "notifications": true,
            "assistant": {"on": false, "provider": null, "model": null}});
        for (key, value) in expected.as_object().unwrap() {
            assert_eq!(&look[key], value, "{key}");
        }
        assert_eq!(look["providers"]["openai"]["online"], json!(true));
        let closed = call("answer", json!({"id": "1", "value": "yes"}));
        assert_eq!(closed, Err(json!("This question is closed.")));
        assert_eq!(call("list_changed_files", json!({})), Ok(json!([])));
        assert_eq!(told(), r#"{"areas":["settings"]}"#);

        std::fs::remove_dir(&database).unwrap();
        let start = call("start_state", json!({})).unwrap();
        assert_eq!(
            (&start["state"], &start["message"]),
            (&json!("ok"), &json!(null))
        );
        assert!(accounts().is_ok());

        // A dropped file, from the drop event to the import.
        let file = dir.path().join("mine.csv");
        std::fs::write(&file, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
        let accept = || {
            call(
                "accept_dropped",
                json!({"paths": [&file], "purpose": "statement"}),
            )
        };
        assert!(accept().is_err());
        let drop = DragDropEvent::Drop {
            paths: vec![file.clone()],
            position: Default::default(),
        };
        window_event(&window.as_ref().window(), &WindowEvent::DragDrop(drop));
        assert_eq!(accept().unwrap()[0]["name"], "mine.csv");
        let account = json!({"name": "Everyday", "type": "checking", "currency": "USD"});
        let account = call(
            "finance_action",
            json!({"name": "save_account", "args": account}),
        );
        assert!(account.is_ok(), "{account:?}");
        assert_eq!(told(), r#"{"areas":["finance"]}"#);
        let id = accounts().unwrap()["accounts"][0]["id"].clone();
        let import = json!({"path": &file, "accountId": id, "choices": {}, "password": null});
        call("preview_statement", import.clone()).unwrap();
        assert!(events.try_recv().is_err(), "a preview changes nothing");
        call("import_statement", import).unwrap();
        assert_eq!(told(), r#"{"areas":["finance"]}"#);
    }
}

/// The model test of spec 02 section 3.5: here, so that it can use the finance tools.
#[cfg(test)]
#[path = "../../../../testdata/questions/model_test.rs"]
mod model_test;
