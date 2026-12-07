//! TREZQORA desktop shell. Thin by design: every rule lives in `trezqora-core` (unit-tested without a UI).
//! Every command re-checks the session on the Rust side; the UI is never trusted.
mod commands;
mod state;

use state::AppState;
use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let paths = state::resolve_paths(app.handle())?;
            app.manage(AppState::new(paths));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::run_wizard,
            commands::login,
            commands::logout,
            commands::lock_session,
            commands::unlock_session,
            commands::tx01_summary,
            commands::chain_health,
            commands::run_backup_now,
            commands::recovery_challenge,
            commands::reset_owner_pin,
            commands::unlock_clock,
            commands::apply_renewal,
            commands::rehost_installation,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TREZQORA");
}
