//! R1 Settings commands (F-03, F-11): printer, paper width, backup folders, FBR POS ID, test print and test backup.
//! Thin wrappers: the core re-checks Owner role, Owner PIN, the licence/clock guard and validates every value.
use crate::commands::{err, lock, now_of, td_ctx, Cmd};
use crate::state::AppState;
use serde::Serialize;
use tauri::State;
use trezqora_core::print;
use trezqora_core::settings::{self, BackupSettings, HardwareSettings, SettingsView};

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::get(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn settings_set_hardware(state: State<'_, AppState>, owner_pin: String, input: HardwareSettings) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_hardware(ctx, &u, &owner_pin, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn settings_set_backup(state: State<'_, AppState>, owner_pin: String, input: BackupSettings) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_backup(ctx, &u, &owner_pin, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn settings_set_fbr_pos_id(state: State<'_, AppState>, owner_pin: String, id: String) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_fbr_pos_id(ctx, &u, &owner_pin, &id, &now_of(&g)).map_err(err)
}

/// F4: supplier-return Owner PIN limit in paisa (Owner + Owner PIN, audit-logged in the core; this counter only).
#[tauri::command]
pub async fn settings_set_supplier_return_limit(state: State<'_, AppState>, owner_pin: String, paisa: i64) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_supplier_return_pin_limit(ctx, &u, &owner_pin, paisa, &now_of(&g)).map_err(err)
}

/// EA-24: optional block of near-expiry sales (Owner + Owner PIN, audit-logged in the core; this counter only).
#[tauri::command]
pub async fn settings_set_near_expiry_block(state: State<'_, AppState>, owner_pin: String, on: bool) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_near_expiry_block(ctx, &u, &owner_pin, on, &now_of(&g)).map_err(err)
}

/// Shop timezone (Owner + Owner PIN + primary counter; every attempt is audit-logged in the core).
#[tauri::command]
pub async fn settings_set_timezone(state: State<'_, AppState>, owner_pin: String, timezone: String) -> Cmd<SettingsView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    settings::set_timezone(ctx, &u, &owner_pin, &timezone, &now_of(&g)).map_err(err)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDto {
    layer: String,
    dir: String,
    ok: bool,
    error: String,
}

/// Writes, re-reads and deletes a small probe file in every backup destination. Creates no backup.
#[tauri::command]
pub async fn settings_test_backup(state: State<'_, AppState>) -> Cmd<Vec<ProbeDto>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let probes = settings::test_backup_folders(ctx, &u, &now_of(&g)).map_err(err)?;
    Ok(probes
        .into_iter()
        .map(|p| ProbeDto {
            layer: p.layer.to_string(),
            dir: p.dir,
            ok: p.ok,
            error: p.error,
        })
        .collect())
}

/// Sends the test page to the configured printer and reports the real result. The spooler/TCP call runs on a worker
/// thread so a dead network printer (3 s timeout) never holds the application lock.
#[tauri::command]
pub async fn settings_test_print(state: State<'_, AppState>) -> Cmd<String> {
    let (setup, bytes) = {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        settings::test_print_bytes(ctx, &u, &now_of(&g)).map_err(err)?
    };
    let target = if setup.connection == "NETWORK" {
        setup.address.clone()
    } else if setup.name.trim().is_empty() {
        "the Windows default printer".to_string()
    } else {
        setup.name.clone()
    };
    tauri::async_runtime::spawn_blocking(move || print::submit(&setup, "PRINTER-TEST", &bytes))
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)?;
    Ok(format!("Test page sent to {target}"))
}
