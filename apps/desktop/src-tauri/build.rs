//! Declares the app's own commands so each one needs an explicit permission
//! in `capabilities/`, like a plugin command does.

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "subscribe",
        "snapshot",
        "status",
        "scopes",
        "approvals",
        "history",
        "journal",
        "start_pairing",
        "cancel_pairing",
        "unpair",
        "pick_folder",
        "add_folder",
        "set_folder_access",
        "remove_folder",
        "decide",
        "undo",
        "stop_task",
        "retry_start",
        "answer_close",
        "set_close_window",
        "set_start_at_login",
        "set_start_in_tray",
        "set_notify_when_hidden",
        "set_mode",
        "mode_would_run",
        "folder_removal",
        "dismiss_bypass_ended",
        "quit_app",
    ]);
    if let Err(e) = tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)) {
        // Build scripts report failure by panicking; there is no other channel.
        #[allow(clippy::panic)]
        {
            panic!("tauri build step failed: {e:#}");
        }
    }
}
