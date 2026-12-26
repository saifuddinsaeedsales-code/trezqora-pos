//! Stage 6 TV01 commands: rights, compliance switches, FBR queue, reports, verifier, Disaster Recovery and the
//! LAN Sync Center. Each one re-checks the session here; the core re-checks role, Owner PIN and primary counter.
use crate::commands::{err, lock, now_of, td_ctx, Cmd};
use crate::lan_net::{self, Found, SyncStatus};
use crate::state::{ensure_boot, AppState, Boot};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};
use trezqora_core::app::{self, JoinInput};
use trezqora_core::auth::{self, Permissions};
use trezqora_core::backup;
use trezqora_core::lan::{self, CounterRow, PairClient, PairConfirmReply, PairHelloReply};
use trezqora_core::license;
use trezqora_core::machine::SystemProbe;
use trezqora_core::restore::{self, RestoreReport};
use trezqora_core::sync::{self, LanLocal};
use trezqora_core::tv::{
    self, Compliance, ComplianceView, FbrJob, FbrRun, NarcoticsRow, NewCashier, PharmacyProfile, RecallRow, Report, UserRow,
};
use trezqora_core::verifier::{self, VerifierReport};

/// Re-reads the signed-in user after a rights change made on this counter.
fn reload(g: &mut crate::state::Inner) {
    let crate::state::Inner { ctx, session, .. } = g;
    if let Some(ctx) = ctx.as_ref() {
        let _ = session.reload(&ctx.conn);
    }
}

// ------------------------------------------------------------------ rights

#[tauri::command]
pub async fn tv_users(state: State<'_, AppState>) -> Cmd<Vec<UserRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::list_users(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn tv_user_create(state: State<'_, AppState>, owner_pin: String, input: NewCashier) -> Cmd<UserRow> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::create_cashier(ctx, &u, &owner_pin, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn tv_user_permissions(state: State<'_, AppState>, owner_pin: String, user_id: i64, permissions: Permissions) -> Cmd<UserRow> {
    let mut g = lock(&state)?;
    let r = {
        let (ctx, u) = td_ctx(&g)?;
        tv::set_permissions(ctx, &u, &owner_pin, user_id, &permissions, &now_of(&g)).map_err(err)?
    };
    reload(&mut g);
    Ok(r)
}

#[tauri::command]
pub async fn tv_user_active(state: State<'_, AppState>, owner_pin: String, user_id: i64, active: bool) -> Cmd<UserRow> {
    let mut g = lock(&state)?;
    let r = {
        let (ctx, u) = td_ctx(&g)?;
        tv::set_user_active(ctx, &u, &owner_pin, user_id, active, &now_of(&g)).map_err(err)?
    };
    reload(&mut g);
    Ok(r)
}

#[tauri::command]
pub async fn tv_user_reset_pin(state: State<'_, AppState>, owner_pin: String, user_id: i64, new_pin: String) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::reset_cashier_pin(ctx, &u, &owner_pin, user_id, &new_pin, &now_of(&g)).map_err(err)
}

// ------------------------------------------------------------------ compliance + FBR queue + reports

#[tauri::command]
pub async fn tv_compliance(state: State<'_, AppState>) -> Cmd<ComplianceView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::get_compliance(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn tv_compliance_set(state: State<'_, AppState>, owner_pin: String, switches: Compliance) -> Cmd<ComplianceView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::set_compliance(ctx, &u, &owner_pin, &switches, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn shop_profile(state: State<'_, AppState>) -> Cmd<PharmacyProfile> {
    let g = lock(&state)?;
    let (ctx, _u) = td_ctx(&g)?;
    tv::get_profile(ctx).map_err(err)
}

#[tauri::command]
pub async fn shop_profile_set(state: State<'_, AppState>, owner_pin: String, profile: PharmacyProfile) -> Cmd<PharmacyProfile> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::set_profile(ctx, &u, &owner_pin, &profile, &now_of(&g)).map_err(err)
}

/// TV01 LAN sync quarantine (Owner, view only): rows from other counters held because they conflict with local data.
#[tauri::command]
pub async fn lan_quarantine(state: State<'_, AppState>) -> Cmd<Vec<sync::QuarantineRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    sync::quarantine_list(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn tv_fbr_queue(state: State<'_, AppState>) -> Cmd<Vec<FbrJob>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::fbr_queue(ctx, &u).map_err(err)
}

/// Owner "Retry now". With no FBR transport configured this only reschedules the jobs.
#[tauri::command]
pub async fn tv_fbr_retry(state: State<'_, AppState>) -> Cmd<FbrRun> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("the FBR queue is Owner-only".into());
    }
    tv::fbr_process_due(&ctx.conn, &tv::NotConfigured, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn tv_narcotics_report(state: State<'_, AppState>, from: String, to: String) -> Cmd<Report<NarcoticsRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    // Blank To = the shop's today, blank From = the first of that month (shop timezone; the PC's clock is never used).
    let (from, to) = trezqora_core::reports::resolve_days(&ctx.conn, &from, &to, &now_of(&g), true).map_err(err)?;
    tv::narcotics_report(ctx, &u, &from, &to, true).map_err(err)
}

#[tauri::command]
pub async fn tv_recall_report(state: State<'_, AppState>) -> Cmd<Report<RecallRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    tv::recall_report(ctx, &u, true).map_err(err)
}

/// A file inside `<data_dir>/Reports`. `starts_with` compares components, so `Reports/../x` would pass it:
/// any `..` part is refused first (LOW hygiene fix).
fn is_report_path(reports: &Path, p: &Path) -> bool {
    use std::path::Component;
    p.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::RootDir | Component::Prefix(_)))
        && p.starts_with(reports)
}

#[tauri::command]
pub async fn tv_reveal_report(state: State<'_, AppState>, path: String) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("reports are Owner-only".into());
    }
    if !is_report_path(&ctx.paths.data_dir.join("Reports"), Path::new(&path)) {
        return Err("not a TREZQORA report".into());
    }
    crate::os::reveal_file(&path)
}

/// "Verify now" (R0, F-05): the Owner check and the audit row take the lock briefly; the full chain scan runs on a
/// worker thread over its own read-only connection, so the POS is not blocked while the verifier reads every chain.
#[tauri::command]
pub async fn tv_verify(state: State<'_, AppState>) -> Cmd<VerifierReport> {
    let (job, u) = {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        (verifier::prepare(ctx, &u).map_err(err)?, u)
    };
    let report = tauri::async_runtime::spawn_blocking(move || job.execute())
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)?;
    let g = lock(&state)?;
    let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
    verifier::record(ctx, &u, &report, &now_of(&g)).map_err(err)?;
    Ok(report)
}

// ------------------------------------------------------------------ Backup Vault + Disaster Recovery

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFileDto {
    path: String,
    name: String,
    size_bytes: u64,
    recorded_sha: Option<String>,
}

#[tauri::command]
pub async fn tv_backups(state: State<'_, AppState>) -> Cmd<Vec<BackupFileDto>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("the Backup Vault is Owner-only".into());
    }
    let dirs = ctx.backup_dirs().map_err(err)?;
    let mut list: Vec<PathBuf> = vec![dirs.fallback_dir.clone()];
    list.extend([dirs.local_dir, dirs.usb_dir, dirs.sync_dir].into_iter().flatten());
    let mut out = Vec::new();
    for d in list {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if backup::parse_backup_name(&name).is_none() {
                continue;
            }
            let p = e.path().display().to_string();
            if out.iter().any(|b: &BackupFileDto| b.path == p) {
                continue;
            }
            out.push(BackupFileDto {
                size_bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                recorded_sha: restore::recorded_sha(&ctx.conn, &name).ok().flatten(),
                path: p,
                name,
            });
        }
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(out)
}

#[tauri::command]
pub async fn tv_restore_check(state: State<'_, AppState>, path: String, recovery_code: String) -> Cmd<RestoreReport> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("restore is Owner-only".into());
    }
    let name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let sha = restore::recorded_sha(&ctx.conn, &name).map_err(err)?;
    restore::check_backup_with(
        &ctx.paths,
        Path::new(&path),
        &recovery_code,
        sha.as_deref(),
        &SystemProbe,
        crate::dpapi::protector(),
    )
    .map_err(err)
}

/// 1-Click Disaster Recovery from TV01: Owner PIN, full check, then switch and reopen. A backup that would remove
/// records posted after it is refused unless `accept_rollback` is set; the core re-checks Owner role and PIN (M3).
#[tauri::command]
pub async fn tv_restore(
    state: State<'_, AppState>,
    path: String,
    recovery_code: String,
    owner_pin: String,
    accept_rollback: Option<bool>,
) -> Cmd<RestoreReport> {
    let accept_rollback = accept_rollback.unwrap_or(false);
    let mut g = lock(&state)?;
    let (sha, owner_id) = {
        let (ctx, u) = td_ctx(&g)?;
        let now = now_of(&g);
        trezqora_core::perms::owner(&u, "restore").map_err(err)?;
        auth::approve_with_owner_pin(&ctx.conn, &ctx.env, u.id, &owner_pin, "RESTORE_REQUESTED", &path, &now).map_err(err)?;
        let name = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let sha = restore::recorded_sha(&ctx.conn, &name).map_err(err)?;
        let dry = restore::check_backup_with(
            &ctx.paths,
            Path::new(&path),
            &recovery_code,
            sha.as_deref(),
            &SystemProbe,
            crate::dpapi::protector(),
        )
        .map_err(err)?;
        // Only the rollback check may be overridden, and only with the explicit flag.
        let blocking = dry
            .checks
            .iter()
            .any(|c| !c.ok && !(accept_rollback && dry.rollback_needed && c.name == "rollback"));
        if blocking {
            return Ok(dry);
        }
        (sha, u.id)
    };
    let approval = restore::RollbackApproval {
        owner_id,
        owner_pin: &owner_pin,
    };
    g.session.logout();
    g.ctx = None; // close the database before its file is switched
    let paths = g.paths.clone();
    let r = restore::restore_with(
        &paths,
        Path::new(&path),
        &recovery_code,
        sha.as_deref(),
        &SystemProbe,
        crate::dpapi::protector(),
        &g.clock,
        accept_rollback.then_some(&approval),
    );
    g.boot = Boot::NotBooted;
    ensure_boot(&mut g);
    r.map_err(err)
}

/// Disaster Recovery when this computer cannot open its data (or is new): the recovery code is the Owner's proof.
#[tauri::command]
pub async fn restore_from_backup(state: State<'_, AppState>, path: String, recovery_code: String) -> Cmd<RestoreReport> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    if g.boot == Boot::Ready {
        return Err("this computer is running; restore from TV01 instead".into());
    }
    g.ctx = None;
    let paths = g.paths.clone();
    let r = restore::restore_from_backup_with(
        &paths,
        Path::new(&path),
        &recovery_code,
        &SystemProbe,
        crate::dpapi::protector(),
        &g.clock,
    )
    .map_err(err)?;
    g.boot = Boot::NotBooted;
    ensure_boot(&mut g);
    Ok(r)
}

// ------------------------------------------------------------------ LAN Sync Center

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanStatusDto {
    local: LanLocal,
    counters: Vec<CounterRow>,
    server_address: Option<String>,
    pairing_open: bool,
    pairing_wrong_attempts: u32,
    last_sync: Option<SyncStatus>,
    pending_push: i64,
}

#[tauri::command]
pub async fn lan_status(state: State<'_, AppState>) -> Cmd<LanStatusDto> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("the LAN Sync Center is Owner-only".into());
    }
    let local = sync::lan_local(&ctx.conn).map_err(err)?;
    let now = now_of(&g);
    let pending_push: i64 = ctx
        .conn
        .query_row(
            "SELECT count(*) FROM lan_sync_outbox WHERE origin_counter_id = ?1 AND id > COALESCE((SELECT MAX(outbox_id) FROM lan_sync_ack), 0)",
            [local.self_counter_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(LanStatusDto {
        counters: lan::list_counters(&ctx.conn).map_err(err)?,
        server_address: g.server.as_ref().map(|s| s.addr.to_string()),
        pairing_open: g.pairing.as_ref().is_some_and(|p| p.is_open(&now)),
        pairing_wrong_attempts: g.pairing.as_ref().map_or(0, |p| p.wrong_attempts()),
        last_sync: g.last_sync.clone(),
        pending_push: if local.is_primary { 0 } else { pending_push },
        local,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCodeDto {
    code: String,
    expires_at: String,
}

#[tauri::command]
pub async fn lan_pairing_start(state: State<'_, AppState>, gate: State<'_, lan_net::Gate>, owner_pin: String) -> Cmd<PairingCodeDto> {
    let mut g = lock(&state)?;
    let (session, code) = {
        let (ctx, u) = td_ctx(&g)?;
        lan::start_pairing(ctx, &u, &owner_pin, &now_of(&g)).map_err(err)?
    };
    g.pairing = Some(session);
    gate.open_pairing(lan::PAIRING_TTL_SECS);
    Ok(PairingCodeDto {
        code: code.code,
        expires_at: code.expires_at,
    })
}

#[tauri::command]
pub async fn lan_pairing_cancel(state: State<'_, AppState>, gate: State<'_, lan_net::Gate>) -> Cmd<()> {
    let mut g = lock(&state)?;
    let (_, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("pairing is Owner-only".into());
    }
    g.pairing = None;
    gate.close_pairing();
    Ok(())
}

#[tauri::command]
pub async fn lan_set_listen(app: AppHandle, state: State<'_, AppState>, owner_pin: String, on: bool, port: i64) -> Cmd<()> {
    {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        sync::set_listen_lan(ctx, &u, &owner_pin, on, port, &now_of(&g)).map_err(err)?;
    }
    lan_net::restart_server(&app);
    Ok(())
}

#[tauri::command]
pub async fn lan_counter_deactivate(state: State<'_, AppState>, owner_pin: String, counter_id: i64) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    lan::deactivate_counter(ctx, &u, &owner_pin, counter_id, &now_of(&g)).map_err(err)
}

/// Secondary: set where the main counter is (`ip:port`), Owner only.
#[tauri::command]
pub async fn lan_set_primary_address(state: State<'_, AppState>, address: String) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    if !u.is_owner() {
        return Err("LAN settings are Owner-only".into());
    }
    let (ip, port) = parse_address(&address)?;
    ctx.conn
        .execute(
            "UPDATE counters SET ip_address = ?1, port = ?2 WHERE is_primary = 1",
            (ip.as_str(), port),
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn lan_sync_now(app: AppHandle, state: State<'_, AppState>) -> Cmd<SyncStatus> {
    {
        let g = lock(&state)?;
        td_ctx(&g)?;
    }
    tauri::async_runtime::spawn_blocking(move || lan_net::sync_now(&app))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn lan_discover(app: AppHandle) -> Cmd<Vec<Found>> {
    tauri::async_runtime::spawn_blocking(move || lan_net::discover(&app))
        .await
        .map_err(|e| e.to_string())?
}

fn parse_address(address: &str) -> Cmd<(String, i64)> {
    let (ip, port) = address.trim().rsplit_once(':').ok_or("use the form 192.168.1.10:47815")?;
    let ip: std::net::IpAddr = ip.parse().map_err(|_| "use the form 192.168.1.10:47815".to_string())?;
    let port: i64 = port.parse().map_err(|_| "bad port".to_string())?;
    if !(1024..=65535).contains(&port) {
        return Err("bad port".into());
    }
    Ok((ip.to_string(), port))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinShopInput {
    address: String,
    code: String,
    license_key: String,
    #[serde(default)]
    counter_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinResultDto {
    recovery_code: String,
    machine_id: String,
    counter_code: String,
    first_sync: SyncStatus,
}

/// Wizard "Join an existing shop": SPAKE2 pairing with the code shown on the main counter, then this computer is
/// set up as a secondary with its own license and receives the shop data with the first sync.
#[tauri::command]
pub async fn join_shop(app: AppHandle, state: State<'_, AppState>, input: JoinShopInput) -> Cmd<JoinResultDto> {
    let (ip, port) = parse_address(&input.address)?;
    let address = format!("{ip}:{port}");
    let machine = {
        let mut g = lock(&state)?;
        ensure_boot(&mut g);
        if g.boot != Boot::NotSetup {
            return Err("this computer is already set up".into());
        }
        g.machine.as_ref().map(|m| m.to_string()).ok_or("machine id unavailable")?
    };
    let name = input.counter_name.clone();
    let code = input.code.clone();
    let addr2 = address.clone();
    let grant = tauri::async_runtime::spawn_blocking(move || -> Cmd<lan::JoinGrant> {
        let (mut client, hello) = PairClient::hello(&code, &machine, &name).map_err(err)?;
        let raw = lan_net::http_post(
            &addr2,
            "/lan/pair/hello",
            &[],
            &serde_json::to_vec(&hello).map_err(|e| e.to_string())?,
        )?;
        let reply: PairHelloReply = serde_json::from_slice(&raw).map_err(|_| "bad answer from the main counter".to_string())?;
        let confirm = client.confirm(&reply).map_err(err)?;
        let raw = lan_net::http_post(
            &addr2,
            "/lan/pair/confirm",
            &[],
            &serde_json::to_vec(&confirm).map_err(|e| e.to_string())?,
        )
        .map_err(|_| "pairing refused: check the 6-digit code (5 wrong codes close pairing)".to_string())?;
        let done: PairConfirmReply = serde_json::from_slice(&raw).map_err(|_| "bad answer from the main counter".to_string())?;
        client.open_grant(&done).map_err(err)
    })
    .await
    .map_err(|e| e.to_string())??;
    let (recovery_code, machine_id, counter_code) = {
        let mut g = lock(&state)?;
        let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
        let (ctx, res) = app::join_setup_with(
            &g.paths,
            &JoinInput {
                license_key: input.license_key.clone(),
                counter_name: input.counter_name.clone(),
            },
            &grant,
            &SystemProbe,
            crate::dpapi::protector(),
            &pk,
            &g.clock,
        )
        .map_err(err)?;
        ctx.conn
            .execute("UPDATE counters SET ip_address = ?1, port = ?2 WHERE id = 1", (ip.as_str(), port))
            .map_err(|e| e.to_string())?;
        let code = ctx.env.counter_code.clone();
        g.ctx = Some(ctx);
        g.boot = Boot::Ready;
        (res.recovery_code, res.machine_id, code)
    };
    let first_sync = tauri::async_runtime::spawn_blocking(move || lan_net::sync_now(&app))
        .await
        .map_err(|e| e.to_string())?;
    Ok(JoinResultDto {
        recovery_code,
        machine_id,
        counter_code,
        first_sync,
    })
}

#[cfg(test)]
mod tests {
    use super::is_report_path;
    use std::path::Path;

    #[test]
    fn report_reveal_refuses_paths_that_leave_the_reports_folder() {
        let r = Path::new("/data/Reports");
        assert!(is_report_path(r, Path::new("/data/Reports/narcotics.pdf")));
        assert!(!is_report_path(r, Path::new("/data/Reports/../trezqora.db")));
        assert!(!is_report_path(r, Path::new("/data/Other/x.pdf")));
    }
}
