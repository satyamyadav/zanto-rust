mod apps;
mod ipc;

/// For `examples/statement_check.rs`.
pub use apps::finance::{compare as compare_statement, describe as describe_statement};

use apps::finance::FinanceApp;
use ipc::files::Picked;
use tauri::{DragDropEvent, Manager, WindowEvent};
use zanto_core::data::DataStore;

/// The data has belonged to this workspace since the first version.
const WORKSPACE: &str = "default";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // single-instance MUST be registered first: a relaunch routes through this
        // callback, which surfaces and focuses the existing main window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            app.manage(DataStore::open(WORKSPACE).expect("open data engine"));
            app.manage(FinanceApp::default());
            app.manage(Picked::default());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                if let Some(picked) = window.try_state::<Picked>() {
                    picked.add(paths);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            ipc::files::pick_files,
            ipc::finance::finance_query,
            ipc::finance::finance_action,
            ipc::finance::finance_read_statement,
            ipc::finance::finance_import_statement,
        ])
        .run(tauri::generate_context!())
        .expect("error while running zanto desktop");
}
