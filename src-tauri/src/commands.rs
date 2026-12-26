use crate::os;
use crate::state::{ensure_boot, AppState, Boot, Inner};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use trezqora_core::app::{self, SetupInput};
use trezqora_core::auth::{self, AuthUser, Permissions};
use trezqora_core::customers::{self, Customer, CustomerInput};
use trezqora_core::custret::{self, CustomerReturnInput, CustomerReturnResult, InvoiceView};
use trezqora_core::discount::{DiscountInput, DiscountRule};
use trezqora_core::dose::DoseResult;
use trezqora_core::drug::{Medicine, MedicineHit, MedicineInput};
use trezqora_core::finance::{self, Statement, Voucher, VoucherInput};
use trezqora_core::grn::{self, GrnInput, GrnResult, GrnView, UrgentInput};
use trezqora_core::importer::{ImportResult, Preview};
use trezqora_core::inventory::{
    self, ApproveResult, BatchRow, CountEntry, CountSummary, CycleCount, DeadStockRow, Discrepancy, StockFilter, StockRow,
};
use trezqora_core::kits::{Kit, KitInput, SaltPair};
use trezqora_core::license;
use trezqora_core::machine::SystemProbe;
use trezqora_core::po::{self, AutoPoResult, PendingShare, Po, PoInput, ShareInfo};
use trezqora_core::pos::{self, HeldBill, Quote, SaleInput, SaleResult, ScanHit};
use trezqora_core::print;
use trezqora_core::receipt;
use trezqora_core::recovery::Purpose;
use trezqora_core::returns::{
    self, Claim, RecallInput, RecalledBatch, ReturnLineInput, ReturnResult, SettlementInput, StockBatch, WriteOffInput, WriteOffResult,
};
use trezqora_core::shift::{self, CloseInput, CloseResult, Shift, ShiftReport, ShiftSummary};
use trezqora_core::suppliers::{self, Supplier, SupplierInput};
use trezqora_core::td;
use trezqora_core::units::PackQty;
use trezqora_core::util::Clock;
use trezqora_core::CoreError;

pub(crate) type Cmd<T> = Result<T, String>;

pub(crate) fn lock<'a>(s: &'a State<'_, AppState>) -> Cmd<std::sync::MutexGuard<'a, Inner>> {
    s.lock().map_err(|_| "internal error: state is unavailable".to_string())
}

pub(crate) fn err(e: CoreError) -> String {
    e.to_string()
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    id: i64,
    username: String,
    full_name: String,
    role: String,
    permissions: Permissions,
}

fn user_dto(u: &AuthUser) -> UserDto {
    UserDto {
        id: u.id,
        username: u.username.clone(),
        full_name: u.full_name.clone(),
        role: u.role.as_str().to_string(),
        permissions: u.permissions.clone(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    /// NOT_SETUP | READY | HARDWARE_MISMATCH | KEY_LOCKED | FAILED
    boot: String,
    error: Option<String>,
    machine_id: Option<String>,
    vendor_key_configured: bool,
    plan: Option<String>,
    license_state: Option<String>,
    license_days_left: Option<i64>,
    clock_state: Option<String>,
    posting_allowed: bool,
    user: Option<UserDto>,
    locked: bool,
    counter_code: Option<String>,
    /// R2-A: the signed licence profile (read-only).
    entitlements: Option<trezqora_core::entitlement::EntitlementView>,
    /// The shop timezone (Settings); the UI shows every time in it.
    shop_timezone: Option<String>,
    /// EA-01: WINDOWS_USER (key locked for this Windows user) or HARDWARE_ONLY (locked at the next start).
    key_protection: Option<String>,
}

fn status_of(g: &Inner) -> StatusDto {
    let (boot, error) = match &g.boot {
        Boot::NotBooted | Boot::NotSetup => ("NOT_SETUP".to_string(), None),
        Boot::Ready => ("READY".to_string(), None),
        Boot::HardwareMismatch => ("HARDWARE_MISMATCH".to_string(), None),
        Boot::KeyLocked => ("KEY_LOCKED".to_string(), None),
        Boot::Failed(m) => ("FAILED".to_string(), Some(m.clone())),
    };
    let now = g.clock.now_utc();
    let st = g.ctx.as_ref().map(|c| c.status_at(&now));
    StatusDto {
        boot,
        error,
        machine_id: g.machine.as_ref().map(|m| m.to_string()),
        vendor_key_configured: license::vendor_public_key().is_ok(),
        plan: st.as_ref().map(|s| s.plan.clone()),
        license_state: st.as_ref().map(|s| s.license_state.clone()),
        license_days_left: st.as_ref().map(|s| s.license_days_left),
        clock_state: st.as_ref().map(|s| s.clock_state.clone()),
        posting_allowed: st.as_ref().is_some_and(|s| s.posting_allowed),
        user: g.session.user().map(user_dto),
        locked: g.session.is_locked(),
        counter_code: g.ctx.as_ref().map(|c| c.env.counter_code.clone()),
        entitlements: st.as_ref().map(|s| s.entitlements.clone()),
        shop_timezone: st.as_ref().map(|s| s.shop_timezone.clone()),
        key_protection: st.as_ref().map(|s| s.key_protection.clone()),
    }
}

#[tauri::command]
pub async fn app_status(state: State<'_, AppState>) -> Cmd<StatusDto> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    Ok(status_of(&g))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardResultDto {
    recovery_code: String,
    machine_id: String,
}

#[tauri::command]
pub async fn run_wizard(state: State<'_, AppState>, input: SetupInput) -> Cmd<WizardResultDto> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    if g.boot != Boot::NotSetup {
        return Err("this computer is already set up".into());
    }
    let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
    let (ctx, res) = app::first_time_setup_with(&g.paths, &input, &SystemProbe, crate::dpapi::protector(), &pk, &g.clock).map_err(err)?;
    g.ctx = Some(ctx);
    g.boot = Boot::Ready;
    Ok(WizardResultDto {
        recovery_code: res.recovery_code,
        machine_id: res.machine_id,
    })
}

#[tauri::command]
pub async fn login(state: State<'_, AppState>, username: String, pin: String) -> Cmd<UserDto> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    let Inner { ctx, session, clock, .. } = &mut *g;
    let ctx = ctx.as_ref().ok_or("the system is not ready")?;
    let user = auth::login(&ctx.conn, &ctx.env, &username, &pin, &clock.now_utc()).map_err(err)?;
    let dto = user_dto(&user);
    session.login(user);
    Ok(dto)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Cmd<()> {
    lock(&state)?.session.logout();
    Ok(())
}

#[tauri::command]
pub async fn lock_session(state: State<'_, AppState>) -> Cmd<()> {
    lock(&state)?.session.lock();
    Ok(())
}

#[tauri::command]
pub async fn unlock_session(state: State<'_, AppState>, pin: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    let Inner { ctx, session, clock, .. } = &mut *g;
    let ctx = ctx.as_ref().ok_or("the system is not ready")?;
    session.unlock(&ctx.conn, &ctx.env, &pin, &clock.now_utc()).map_err(err)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupHealthDto {
    layer: String,
    status: String,
    at: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditRowDto {
    event_type: String,
    at: String,
    reference_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerRadarDto {
    backups: Vec<BackupHealthDto>,
    recent_events: Vec<AuditRowDto>,
    /// EA-33: cashier PIN lockouts the Owner has not marked as seen.
    pin_lock_alerts: Vec<auth::PinLockAlert>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tx01Dto {
    held_bills: i64,
    expiry_alerts: i64,
    /// Present for the Owner only (Cashier Blind View hides everything else).
    owner: Option<OwnerRadarDto>,
}

#[tauri::command]
pub async fn tx01_summary(state: State<'_, AppState>) -> Cmd<Tx01Dto> {
    let g = lock(&state)?;
    let user = g.session.require_user().map_err(err)?;
    let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
    let c = &ctx.conn;
    let q = |sql: &str| -> Cmd<i64> { c.query_row(sql, [], |r| r.get(0)).map_err(|e| e.to_string()) };
    let held = q("SELECT count(*) FROM held_bills")?;
    // Local date (shop timezone), the same day TI01 uses; the UTC date was a day off before 05:00 PKT.
    let today = trezqora_core::expiry::local_today(c, &g.clock.now_utc()).map_err(|e| e.to_string())?;
    let expiring: i64 = c
        .query_row(
            "SELECT count(*) FROM stock_batches WHERE remaining_ea > 0 AND batch_status = 'ACTIVE' AND expiry_date <= date(?1, '+30 days')",
            [&today],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let owner = if user.is_owner() {
        let mut st = c
            .prepare("SELECT layer, status, created_at, destination_path FROM backup_logs ORDER BY id DESC LIMIT 6")
            .map_err(|e| e.to_string())?;
        let backups = st
            .query_map([], |r| {
                Ok(BackupHealthDto {
                    layer: r.get(0)?,
                    status: r.get(1)?,
                    at: r.get(2)?,
                    path: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut st = c
            .prepare("SELECT event_type, created_at, reference_code FROM audit_log ORDER BY id DESC LIMIT 8")
            .map_err(|e| e.to_string())?;
        let recent_events = st
            .query_map([], |r| {
                Ok(AuditRowDto {
                    event_type: r.get(0)?,
                    at: r.get(1)?,
                    reference_code: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let pin_lock_alerts = auth::pin_lock_alerts(c).map_err(err)?;
        Some(OwnerRadarDto {
            backups,
            recent_events,
            pin_lock_alerts,
        })
    } else {
        None
    };
    Ok(Tx01Dto {
        held_bills: held,
        expiry_alerts: expiring,
        owner,
    })
}

/// EA-33: the Owner marks every open cashier PIN lockout alert as seen (one audit row). Owner only, re-checked in core.
#[tauri::command]
pub async fn pin_lock_alerts_ack(state: State<'_, AppState>) -> Cmd<i64> {
    let g = lock(&state)?;
    let u = g.session.require_owner().map_err(err)?.clone();
    let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
    auth::ack_pin_lock_alerts(&ctx.conn, &ctx.env, &u, &now_of(&g)).map_err(err)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainHealthDto {
    ok: bool,
    chains_checked: usize,
    rows_checked: i64,
    issues: Vec<String>,
}

#[tauri::command]
pub async fn chain_health(state: State<'_, AppState>) -> Cmd<ChainHealthDto> {
    // EA-03: the lock is held only to check the Owner and prepare a read-only job; the walk over every chain runs on
    // a worker thread, so the counter and LAN sync keep working meanwhile.
    let job = {
        let g = lock(&state)?;
        let u = g.session.require_owner().map_err(err)?;
        let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
        trezqora_core::verifier::prepare(ctx, u).map_err(err)?
    };
    let reports = tauri::async_runtime::spawn_blocking(move || job.chain_health())
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)?;
    let issues = reports
        .iter()
        .filter(|r| !r.ok())
        .map(|r| format!("{} ({}): {:?}", r.table, r.counter_code, r.issues))
        .collect::<Vec<_>>();
    Ok(ChainHealthDto {
        ok: issues.is_empty(),
        chains_checked: reports.len(),
        rows_checked: reports.iter().map(|r| r.rows).sum(),
        issues,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupOutcomeDto {
    layer: String,
    ok: bool,
    path: String,
    error: String,
}

/// Manual backup (R0, F-05): the lock is held only to prepare and to record; the snapshot, the file writes and the
/// read-back verification run on a worker thread, so the counter keeps selling while a backup is written.
#[tauri::command]
pub async fn run_backup_now(state: State<'_, AppState>) -> Cmd<Vec<BackupOutcomeDto>> {
    let job = {
        let g = lock(&state)?;
        g.session.require_owner().map_err(err)?;
        let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
        ctx.prepare_backup("MANUAL", &g.clock).map_err(err)?
    };
    let (job, mut out) = tauri::async_runtime::spawn_blocking(move || {
        let out = job.execute();
        (job, out)
    })
    .await
    .map_err(|e| e.to_string())?;
    {
        let g = lock(&state)?;
        let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
        ctx.finish_backup(&job, &out, &g.clock).map_err(err)?;
    }
    // Configured USB / synced folders that were not found: listed for the Owner, not logged as a failed backup.
    out.extend(job.not_found());
    Ok(out
        .into_iter()
        .map(|o| BackupOutcomeDto {
            layer: o.layer.to_string(),
            ok: o.ok,
            path: o.path,
            error: o.error,
        })
        .collect())
}

/// Backup health for the status strip and Settings: last good backup, last failure, single-disk warning.
#[tauri::command]
pub async fn backup_status(state: State<'_, AppState>) -> Cmd<trezqora_core::backup_sched::BackupStatus> {
    let (mut status, dirs) = {
        let g = lock(&state)?;
        g.session.require_owner().map_err(err)?;
        let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
        (ctx.backup_status(&g.clock).map_err(err)?, ctx.backup_dirs().map_err(err)?)
    };
    // Off the application lock: an offline USB drive or network share must never hold up a sale.
    status.missing_folders = tauri::async_runtime::spawn_blocking(move || trezqora_core::backup_sched::missing_folders(&dirs))
        .await
        .map_err(|e| e.to_string())?;
    Ok(status)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeDto {
    machine_id: String,
    nonce: String,
}

fn purpose(s: &str) -> Cmd<Purpose> {
    match s {
        "OWNER_PIN_RESET" => Ok(Purpose::OwnerPinReset),
        "CLOCK_UNLOCK" => Ok(Purpose::ClockUnlock),
        _ => Err("unknown recovery purpose".into()),
    }
}

/// Available without login on purpose: the locked-out Owner needs it to get a vendor token.
#[tauri::command]
pub async fn recovery_challenge(state: State<'_, AppState>, purpose_name: String) -> Cmd<ChallengeDto> {
    let g = lock(&state)?;
    let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
    let nonce = ctx.challenge(purpose(&purpose_name)?, &g.clock).map_err(err)?;
    Ok(ChallengeDto {
        machine_id: ctx.machine.to_string(),
        nonce,
    })
}

#[tauri::command]
pub async fn reset_owner_pin(state: State<'_, AppState>, token: String, new_pin: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
    let Inner { ctx, clock, .. } = &mut *g;
    let ctx = ctx.as_mut().ok_or("the system is not ready")?;
    ctx.reset_owner_pin(&token, &new_pin, &pk, clock).map_err(err)
}

#[tauri::command]
pub async fn unlock_clock(state: State<'_, AppState>, owner_pin: String, token: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
    let Inner { ctx, clock, .. } = &mut *g;
    let ctx = ctx.as_mut().ok_or("the system is not ready")?;
    let owner = auth::first_owner_id(&ctx.conn).map_err(err)?.ok_or("no owner account")?;
    ctx.unlock_clock(owner, &owner_pin, &token, &pk, clock).map_err(err)
}

#[tauri::command]
pub async fn apply_renewal(state: State<'_, AppState>, key: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    g.session.require_owner().map_err(err)?;
    let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
    let Inner { ctx, clock, .. } = &mut *g;
    let ctx = ctx.as_mut().ok_or("the system is not ready")?;
    ctx.apply_renewal(&key, &pk, clock).map_err(err)
}

/// Moves this installation to a new computer (recovery code + a license issued for the new machine).
#[tauri::command]
pub async fn rehost_installation(state: State<'_, AppState>, recovery_code: String, license_key: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    if g.boot != Boot::HardwareMismatch {
        return Err("rehosting is only available when this computer does not match the installation".into());
    }
    let pk = license::vendor_public_key().map_err(|e| e.to_string())?;
    app::rehost_with(
        &g.paths,
        &recovery_code,
        &license_key,
        &SystemProbe,
        crate::dpapi::protector(),
        &pk,
        &g.clock,
    )
    .map_err(err)?;
    g.boot = Boot::NotBooted;
    ensure_boot(&mut g);
    Ok(())
}

/// EA-01: this Windows user cannot open the database key (Windows reinstalled, profile reset) on the same computer.
/// The Owner's recovery code opens it and locks it again for this Windows user; no licence key is needed. Only
/// while the start is blocked by exactly that; a wrong code changes nothing. Audit-logged in the core.
#[tauri::command]
pub async fn unlock_key_with_recovery_code(state: State<'_, AppState>, recovery_code: String) -> Cmd<()> {
    let mut g = lock(&state)?;
    ensure_boot(&mut g);
    if g.boot != Boot::KeyLocked {
        return Err("the recovery code is only asked for here when this Windows user cannot open the database key".into());
    }
    app::unlock_key(&g.paths, &recovery_code, &SystemProbe, crate::dpapi::protector(), &g.clock).map_err(err)?;
    g.boot = Boot::NotBooted;
    ensure_boot(&mut g);
    Ok(())
}

// ------------------------------------------------------------------ TD01 Drug Master (Stage 2)
// Each command re-checks the session here (locked/not signed in fails), and `trezqora_core::td` re-checks the
// role (Owner-only writes, Owner PIN for discount matrix and import) and the posting lock.

/// Signed-in, unlocked user plus the ready context; every TD01 command starts here.
pub(crate) fn td_ctx(g: &Inner) -> Cmd<(&trezqora_core::app::CoreContext, AuthUser)> {
    let user = g.session.require_user().map_err(err)?.clone();
    let ctx = g.ctx.as_ref().ok_or("the system is not ready")?;
    Ok((ctx, user))
}

#[tauri::command]
pub async fn td_search(
    state: State<'_, AppState>,
    text: String,
    limit: Option<i64>,
    include_inactive: Option<bool>,
) -> Cmd<Vec<MedicineHit>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::search(ctx, &u, &text, limit.unwrap_or(50), include_inactive.unwrap_or(false)).map_err(err)
}

#[tauri::command]
pub async fn td_get_medicine(state: State<'_, AppState>, id: i64) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::get(ctx, &u, id).map_err(err)
}

#[tauri::command]
pub async fn td_create_medicine(state: State<'_, AppState>, input: MedicineInput, barcodes: Option<Vec<td::NewBarcode>>) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::create(ctx, &u, &input, &barcodes.unwrap_or_default(), &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_update_medicine(state: State<'_, AppState>, id: i64, expected_version: i64, input: MedicineInput) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::update(ctx, &u, id, expected_version, &input, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_set_medicine_active(state: State<'_, AppState>, id: i64, active: bool) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::set_active(ctx, &u, id, active, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_add_barcode(state: State<'_, AppState>, medicine_id: i64, barcode: td::NewBarcode) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::add_barcode(ctx, &u, medicine_id, &barcode, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_remove_barcode(state: State<'_, AppState>, barcode_id: i64) -> Cmd<Medicine> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::remove_barcode(ctx, &u, barcode_id, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_lookup_barcode(state: State<'_, AppState>, barcode: String) -> Cmd<Option<td::BarcodeHit>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    Ok(td::lookup_barcode(&ctx.index, &u, &barcode))
}

#[tauri::command]
pub async fn td_pack_breakdown(state: State<'_, AppState>, medicine_id: i64, ea: i64) -> Cmd<PackQty> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::pack_breakdown(ctx, &u, medicine_id, ea).map_err(err)
}

#[tauri::command]
pub async fn td_list_discounts(state: State<'_, AppState>) -> Cmd<Vec<DiscountRule>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::list_discounts(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn td_save_discount(state: State<'_, AppState>, owner_pin: String, input: DiscountInput) -> Cmd<DiscountRule> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::save_discount(ctx, &u, &owner_pin, &input, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_list_kits(state: State<'_, AppState>) -> Cmd<Vec<Kit>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::list_kits(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn td_save_kit(state: State<'_, AppState>, input: KitInput) -> Cmd<Kit> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::save_kit(ctx, &u, &input, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_list_salts(state: State<'_, AppState>) -> Cmd<Vec<SaltPair>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::list_salts(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn td_save_salt(state: State<'_, AppState>, input: SaltPair) -> Cmd<SaltPair> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::save_salt(ctx, &u, &input, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_remove_salt(state: State<'_, AppState>, id: i64) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::remove_salt(ctx, &u, id, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_import_template(state: State<'_, AppState>) -> Cmd<String> {
    let g = lock(&state)?;
    let (_, u) = td_ctx(&g)?;
    td::import_template(&u).map_err(err)
}

#[tauri::command]
pub async fn td_import_preview(state: State<'_, AppState>, file_name: String, bytes: Vec<u8>) -> Cmd<Preview> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    td::import_preview(ctx, &u, &file_name, &bytes, &g.clock.now_utc()).map_err(err)
}

#[tauri::command]
pub async fn td_import_commit(
    state: State<'_, AppState>,
    owner_pin: String,
    file_name: String,
    bytes: Vec<u8>,
    file_digest: String,
) -> Cmd<ImportResult> {
    let mut g = lock(&state)?;
    let u = g.session.require_user().map_err(err)?.clone();
    let now = g.clock.now_utc();
    let ctx = g.ctx.as_mut().ok_or("the system is not ready")?;
    td::import_commit(ctx, &u, &owner_pin, &file_name, &bytes, &file_digest, &now).map_err(err)
}

// ------------------------------------------------------------------ TP01 / TM01 (Stage 3)
// Each command re-checks the session here; the core functions re-check role/permission and the posting lock.

pub(crate) fn now_of(g: &Inner) -> String {
    g.clock.now_utc()
}

#[tauri::command]
pub async fn sup_list(state: State<'_, AppState>, include_inactive: Option<bool>) -> Cmd<Vec<Supplier>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    suppliers::list(ctx, &u, include_inactive.unwrap_or(false)).map_err(err)
}

#[tauri::command]
pub async fn sup_create(state: State<'_, AppState>, input: SupplierInput) -> Cmd<Supplier> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    suppliers::create(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn sup_update(state: State<'_, AppState>, id: i64, expected_version: i64, input: SupplierInput) -> Cmd<Supplier> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    suppliers::update(ctx, &u, id, expected_version, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn po_list(state: State<'_, AppState>, status: Option<String>) -> Cmd<Vec<Po>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::list(ctx, &u, status.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn po_create(state: State<'_, AppState>, input: PoInput) -> Cmd<Po> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::create_draft(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn po_update(state: State<'_, AppState>, id: i64, input: PoInput) -> Cmd<Po> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::update_draft(ctx, &u, id, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn po_approve(state: State<'_, AppState>, id: i64, owner_pin: String) -> Cmd<Po> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::approve(ctx, &u, &owner_pin, id, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn po_cancel(state: State<'_, AppState>, id: i64, reason: String) -> Cmd<Po> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::cancel(ctx, &u, id, &reason, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn po_auto_generate(state: State<'_, AppState>) -> Cmd<AutoPoResult> {
    // R0 (F-05): the heavy reads run on a worker thread over a read-only snapshot; the lock is held only to check the
    // role, then to re-validate and write the drafts, so billing is never queued behind the stock/velocity scan.
    let (job, u) = {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        (po::prepare_auto_pos(ctx, &u, &now_of(&g)).map_err(err)?, u)
    };
    let plan = tauri::async_runtime::spawn_blocking(move || job.execute())
        .await
        .map_err(|e| e.to_string())?
        .map_err(err)?;
    let g = lock(&state)?;
    let (ctx, u2) = td_ctx(&g)?;
    if u2.id != u.id {
        return Err("the signed-in user changed while the order list was being prepared; please run it again".into());
    }
    po::finish_auto_pos(ctx, &u2, plan, &now_of(&g)).map_err(err)
}

/// Opens the pre-addressed WhatsApp chat and reveals the PDF for the Owner to attach. If the link cannot be
/// opened the share is queued again (offline).
#[tauri::command]
pub async fn po_share(state: State<'_, AppState>, id: i64) -> Cmd<ShareInfo> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let now = now_of(&g);
    let info = po::share(ctx, &u, id, &now).map_err(err)?;
    if let Err(e) = os::open_whatsapp(&info.wa_url) {
        po::requeue_share(ctx, &u, id, &e, &now).map_err(err)?;
        return Err(format!("{e}; the share was queued to try again"));
    }
    let _ = os::reveal_file(&info.pdf_path);
    Ok(info)
}

#[tauri::command]
pub async fn po_pending_shares(state: State<'_, AppState>) -> Cmd<Vec<PendingShare>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    po::pending_shares(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn grn_post(state: State<'_, AppState>, input: GrnInput, invoice_override_pin: Option<String>) -> Cmd<GrnResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    // EA-10: the Owner PIN is sent only to accept a repeated supplier invoice number (Rust checks and logs it).
    let pin = invoice_override_pin.unwrap_or_default();
    grn::post_with_invoice_override(ctx, &u, &input, &pin, &now_of(&g)).map_err(err)
}

/// EA-35: read-only MRP sanity check before posting a GRN (warning only; Rust re-checks the right).
#[tauri::command]
pub async fn grn_mrp_check(state: State<'_, AppState>, lines: Vec<grn::MrpLine>) -> Cmd<Vec<String>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    grn::mrp_check(ctx, &u, &lines).map_err(err)
}

#[tauri::command]
pub async fn grn_post_urgent(state: State<'_, AppState>, input: UrgentInput, invoice_override_pin: Option<String>) -> Cmd<GrnResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let pin = invoice_override_pin.unwrap_or_default();
    grn::post_urgent_with_invoice_override(ctx, &u, &input, &pin, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn grn_get(state: State<'_, AppState>, number: String) -> Cmd<GrnView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    grn::get_by_number(ctx, &u, &number).map_err(err)
}

/// SAP-grade item 4: read-only document flow. The core checks the right to view every document it returns.
#[tauri::command]
pub async fn doc_flow(state: State<'_, AppState>, kind: String, number: String) -> Cmd<trezqora_core::docflow::DocFlow> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::docflow::related(ctx, &u, &kind, &number).map_err(err)
}

#[tauri::command]
pub async fn ret_post(
    state: State<'_, AppState>,
    grn_number: String,
    lines: Vec<ReturnLineInput>,
    owner_pin: Option<String>,
) -> Cmd<ReturnResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let pin = owner_pin.unwrap_or_default();
    returns::post_supplier_return(ctx, &u, &grn_number, &lines, &pin, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn claims_list(state: State<'_, AppState>, pending_only: bool) -> Cmd<Vec<Claim>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::list_claims(ctx, &u, pending_only).map_err(err)
}

#[tauri::command]
pub async fn claim_settle(state: State<'_, AppState>, input: SettlementInput) -> Cmd<i64> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::settle_claim(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn stock_batches(state: State<'_, AppState>, medicine_id: i64) -> Cmd<Vec<StockBatch>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::batches_with_stock(ctx, &u, medicine_id).map_err(err)
}

#[tauri::command]
pub async fn stock_write_off(state: State<'_, AppState>, owner_pin: String, input: WriteOffInput) -> Cmd<WriteOffResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::write_off(ctx, &u, &owner_pin, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn recall_record(state: State<'_, AppState>, input: RecallInput) -> Cmd<Vec<RecalledBatch>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::record_recall(ctx, &u, &input, &now_of(&g)).map_err(err)
}

/// EA-12: Owner puts a batch on hold (never sold) or releases it; Owner PIN and reason checked in Rust.
#[tauri::command]
pub async fn batch_hold(state: State<'_, AppState>, owner_pin: String, batch_id: i64, reason: String, hold: bool) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let now = now_of(&g);
    if hold {
        returns::hold_batch(ctx, &u, &owner_pin, batch_id, &reason, &now).map_err(err)
    } else {
        returns::release_batch(ctx, &u, &owner_pin, batch_id, &reason, &now).map_err(err)
    }
}

/// EA-12: Owner releases a DRAP recall that was withdrawn; Owner PIN and reason checked in Rust.
#[tauri::command]
pub async fn recall_release(state: State<'_, AppState>, owner_pin: String, recall_ref: String, reason: String) -> Cmd<Vec<RecalledBatch>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::release_recall(ctx, &u, &owner_pin, &recall_ref, &reason, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn recall_radar(state: State<'_, AppState>) -> Cmd<Vec<RecalledBatch>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    returns::recall_radar(ctx, &u).map_err(err)
}

// ------------------------------------------------------------------ Stage 4: TS01 POS & returns

#[tauri::command]
pub async fn shift_current(state: State<'_, AppState>) -> Cmd<Option<Shift>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    shift::current(&ctx.conn, ctx.env.counter_id, u.id).map_err(err)
}

#[tauri::command]
pub async fn shift_open(state: State<'_, AppState>, opening_float_paisa: i64) -> Cmd<Shift> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    shift::open(ctx, &u, opening_float_paisa, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn pos_scan(state: State<'_, AppState>, code: String) -> Cmd<Vec<ScanHit>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::scan(ctx, &u, &code).map_err(err)
}

#[tauri::command]
pub async fn pos_quote(state: State<'_, AppState>, input: SaleInput) -> Cmd<Quote> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::quote(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn pos_dose(state: State<'_, AppState>, medicine_id: i64, pattern: String, duration: String) -> Cmd<DoseResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::dose_for(ctx, &u, medicine_id, &pattern, &duration).map_err(err)
}

/// Sends a receipt on a background thread so `Ctrl+S` never waits on the printer. A failure is reported to the
/// window as a `print_failed` event (the sale is already committed; the cashier can reprint).
fn print_in_background(app: AppHandle, setup: print::PrinterSetup, job: String, bytes: Vec<u8>) {
    std::thread::spawn(move || {
        if let Err(e) = print::submit(&setup, &job, &bytes) {
            let _ = app.emit("print_failed", serde_json::json!({ "invoiceNumber": job, "error": e.to_string() }));
        }
    });
}

/// `Ctrl+S`: post (atomic) then hand the receipt to the printer in the background.
#[tauri::command]
pub async fn pos_post(app: AppHandle, state: State<'_, AppState>, input: SaleInput) -> Cmd<SaleResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let now = now_of(&g);
    let sale = pos::post_sale(ctx, &u, &input, &now).map_err(err)?;
    match receipt::build(&ctx.conn, sale.invoice_id, false).and_then(|r| Ok((r, print::setup(&ctx.conn)?))) {
        Ok((r, setup)) => print_in_background(app, setup, sale.invoice_number.clone(), receipt::escpos(&r)),
        Err(e) => {
            let _ = app.emit(
                "print_failed",
                serde_json::json!({ "invoiceNumber": sale.invoice_number, "error": e.to_string() }),
            );
        }
    }
    Ok(sale)
}

#[tauri::command]
pub async fn pos_reprint(app: AppHandle, state: State<'_, AppState>, invoice_number: String) -> Cmd<receipt::Receipt> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    let r = pos::receipt_for(ctx, &u, &invoice_number, true, &now_of(&g)).map_err(err)?;
    let setup = print::setup(&ctx.conn).map_err(err)?;
    print_in_background(app, setup, r.invoice_number.clone(), receipt::escpos(&r));
    Ok(r)
}

#[tauri::command]
pub async fn pos_hold(state: State<'_, AppState>, customer_id: Option<i64>, cart_json: String) -> Cmd<HeldBill> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::hold(ctx, &u, customer_id, &cart_json, &now_of(&g)).map_err(err)
}

// CP-30: crash-safe open bill. Same user + same counter only (td_ctx needs a logged-in, unlocked session).
#[tauri::command]
pub async fn pos_draft_save(state: State<'_, AppState>, draft: trezqora_core::drafts::DraftInput) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::drafts::save(ctx, &u, &draft, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn pos_draft_status(state: State<'_, AppState>) -> Cmd<trezqora_core::drafts::DraftStatus> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::drafts::status(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn pos_draft_resume(state: State<'_, AppState>) -> Cmd<trezqora_core::drafts::Resumed> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::drafts::resume(ctx, &u, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn pos_draft_discard(state: State<'_, AppState>) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::drafts::discard(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn pos_held_list(state: State<'_, AppState>) -> Cmd<Vec<HeldBill>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::list_held(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn pos_recall(state: State<'_, AppState>, id: i64) -> Cmd<HeldBill> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::recall_held(ctx, &u, id, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn pos_line_cancel(state: State<'_, AppState>, medicine_id: i64, qty_ea: i64) -> Cmd<()> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    pos::log_line_cancel(ctx, &u, medicine_id, qty_ea, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn cust_search(state: State<'_, AppState>, text: String) -> Cmd<Vec<Customer>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    customers::search(ctx, &u, &text).map_err(err)
}

#[tauri::command]
pub async fn cust_create(state: State<'_, AppState>, input: CustomerInput) -> Cmd<Customer> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    customers::create(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn cust_set_limit(state: State<'_, AppState>, id: i64, limit_paisa: i64) -> Cmd<Customer> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    customers::set_credit_limit(ctx, &u, id, limit_paisa, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn cret_lookup(state: State<'_, AppState>, invoice_ref: String) -> Cmd<InvoiceView> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    custret::lookup(ctx, &u, &invoice_ref).map_err(err)
}

#[tauri::command]
pub async fn cret_post(state: State<'_, AppState>, input: CustomerReturnInput) -> Cmd<CustomerReturnResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    custret::post(ctx, &u, &input, &now_of(&g)).map_err(err)
}

// ------------------------------------------------------------------ Stage 5: TF01 finance

/// `Ctrl+S` on the blind closing: lock the shift (chained), then print the closing slip and take the shift-close
/// backup. Neither the slip nor the backup can undo the close; their failures are reported as events.
#[tauri::command]
pub async fn shift_close(app: AppHandle, state: State<'_, AppState>, input: CloseInput) -> Cmd<CloseResult> {
    let (r, job) = {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        let r = shift::close(ctx, &u, &input, &now_of(&g)).map_err(err)?;
        slip_and_backup_job(&app, &g, ctx, r)
    };
    finish_close_backup(app, state, r, job).await
}

/// EA-09: the Owner closes a cashier's abandoned shift on this counter (Owner role, Owner PIN and reason checked in
/// Rust); then the same closing slip and shift-close backup as `shift_close`.
#[tauri::command]
pub async fn shift_force_close(
    app: AppHandle,
    state: State<'_, AppState>,
    shift_id: i64,
    input: CloseInput,
    reason: String,
    owner_pin: String,
) -> Cmd<CloseResult> {
    let (r, job) = {
        let g = lock(&state)?;
        let (ctx, u) = td_ctx(&g)?;
        let r = shift::force_close(ctx, &u, shift_id, &input, &reason, &owner_pin, &now_of(&g)).map_err(err)?;
        slip_and_backup_job(&app, &g, ctx, r)
    };
    finish_close_backup(app, state, r, job).await
}

/// After a shift close: print the closing slip in the background and prepare the shift-close backup job.
fn slip_and_backup_job(
    app: &AppHandle,
    g: &Inner,
    ctx: &trezqora_core::app::CoreContext,
    r: CloseResult,
) -> (CloseResult, trezqora_core::Result<trezqora_core::backup::BackupJob>) {
    match shift::closing_slip(&ctx.conn, &r).and_then(|slip| Ok((slip, print::setup(&ctx.conn)?))) {
        Ok((slip, setup)) => print_in_background(app.clone(), setup, slip.invoice_number.clone(), receipt::escpos(&slip)),
        Err(e) => {
            let _ = app.emit(
                "print_failed",
                serde_json::json!({ "invoiceNumber": format!("SHIFT-{}", r.shift_id), "error": e.to_string() }),
            );
        }
    }
    let job = ctx.prepare_backup("SHIFT_CLOSE", &g.clock);
    (r, job)
}

async fn finish_close_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    r: CloseResult,
    job: trezqora_core::Result<trezqora_core::backup::BackupJob>,
) -> Cmd<CloseResult> {
    // The shift is already closed and chained; the backup (off the lock, R0 F-05) can only report, never undo.
    let failure: Option<String> = match job {
        Err(e) => Some(e.to_string()),
        Ok(job) => match tauri::async_runtime::spawn_blocking(move || {
            let out = job.execute();
            (job, out)
        })
        .await
        {
            Err(e) => Some(e.to_string()),
            Ok((job, out)) => match lock(&state) {
                Err(e) => Some(e),
                Ok(g) => match g.ctx.as_ref() {
                    None => Some("the system is not ready".to_string()),
                    Some(ctx) => match ctx.finish_backup(&job, &out, &g.clock) {
                        Err(e) => Some(e.to_string()),
                        Ok(_) => {
                            let errors: Vec<String> = out.iter().filter(|o| !o.ok).map(|o| format!("{}: {}", o.layer, o.error)).collect();
                            (!errors.is_empty()).then(|| errors.join("; "))
                        }
                    },
                },
            },
        },
    };
    if let Some(error) = failure {
        let _ = app.emit("backup_failed", serde_json::json!({ "error": error }));
    }
    Ok(r)
}

#[tauri::command]
pub async fn shift_report(state: State<'_, AppState>, shift_id: i64) -> Cmd<ShiftReport> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    shift::report(ctx, &u, shift_id).map_err(err)
}

#[tauri::command]
pub async fn shift_list(state: State<'_, AppState>, limit: Option<i64>) -> Cmd<Vec<ShiftSummary>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    shift::list(ctx, &u, limit.unwrap_or(50)).map_err(err)
}

#[tauri::command]
pub async fn fin_post_voucher(state: State<'_, AppState>, input: VoucherInput) -> Cmd<Voucher> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    finance::post_voucher(ctx, &u, &input, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn fin_vouchers(state: State<'_, AppState>, limit: Option<i64>) -> Cmd<Vec<Voucher>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    finance::list_vouchers(ctx, &u, limit.unwrap_or(100)).map_err(err)
}

#[tauri::command]
pub async fn fin_statement(state: State<'_, AppState>, party_type: String, party_id: i64) -> Cmd<Statement> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    finance::party_statement(ctx, &u, &party_type, party_id).map_err(err)
}

// ------------------------------------------------------------------ Stage 5: TI01 inventory

#[tauri::command]
pub async fn ti_stock(state: State<'_, AppState>, filter: StockFilter) -> Cmd<Vec<StockRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::stock_radar(ctx, &u, &filter, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_expiry(state: State<'_, AppState>, within_days: i64) -> Cmd<Vec<BatchRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::expiry_radar(ctx, &u, within_days, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_blocked(state: State<'_, AppState>) -> Cmd<Vec<BatchRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::blocked_batches(ctx, &u, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_dead_stock(state: State<'_, AppState>, days: i64) -> Cmd<Vec<DeadStockRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::dead_stock(ctx, &u, days, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_discrepancies(state: State<'_, AppState>) -> Cmd<Vec<Discrepancy>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::discrepancies(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn ti_count_list(state: State<'_, AppState>) -> Cmd<Vec<CountSummary>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::list_counts(ctx, &u).map_err(err)
}

#[tauri::command]
pub async fn ti_count_start(state: State<'_, AppState>, medicine_ids: Vec<i64>) -> Cmd<CycleCount> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::start_count(ctx, &u, &medicine_ids, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_count_get(state: State<'_, AppState>, id: i64) -> Cmd<CycleCount> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::get_count(ctx, &u, id).map_err(err)
}

#[tauri::command]
pub async fn ti_count_record(state: State<'_, AppState>, id: i64, entries: Vec<CountEntry>) -> Cmd<CycleCount> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::record_counts(ctx, &u, id, &entries, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_count_approve(state: State<'_, AppState>, id: i64, owner_pin: String) -> Cmd<ApproveResult> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::approve_count(ctx, &u, &owner_pin, id, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn ti_count_refresh(state: State<'_, AppState>, id: i64) -> Cmd<CycleCount> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    inventory::refresh_count(ctx, &u, id, &now_of(&g)).map_err(err)
}

// ------------------------------------------------------------------ Capsule Round: read-only reports (TS04, TF04, Dashboard)

#[tauri::command]
pub async fn rpt_invoices(
    state: State<'_, AppState>,
    filter: trezqora_core::reports::InvoiceFilter,
) -> Cmd<Vec<trezqora_core::reports::InvoiceRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::reports::invoice_list(ctx, &u, &filter, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn rpt_sales(state: State<'_, AppState>, from: String, to: String) -> Cmd<trezqora_core::reports::SalesReport> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::reports::sales_report(ctx, &u, &from, &to, &now_of(&g)).map_err(err)
}

/// A5: vouchers with no shift (in no blind closing), per shop day. Owner only (checked in core).
#[tauri::command]
pub async fn rpt_outside_closing(state: State<'_, AppState>, from: String, to: String) -> Cmd<trezqora_core::reports::OutsideClosing> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::reports::vouchers_outside_closing(ctx, &u, &from, &to, &now_of(&g)).map_err(err)
}

/// EA-11: supplier ageing (Owner only, checked in core).
#[tauri::command]
pub async fn rpt_supplier_ageing(state: State<'_, AppState>) -> Cmd<trezqora_core::ageing::Ageing> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::ageing::supplier_ageing(ctx, &u, &now_of(&g)).map_err(err)
}

/// EA-11: Customer Credit ageing (tf_khata_recovery or Owner, checked in core).
#[tauri::command]
pub async fn rpt_customer_ageing(state: State<'_, AppState>) -> Cmd<trezqora_core::ageing::Ageing> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::ageing::customer_ageing(ctx, &u, &now_of(&g)).map_err(err)
}

/// EA-11: the open bills of one supplier (Owner) or customer (tf_khata_recovery), checked in core.
#[tauri::command]
pub async fn rpt_open_bills(state: State<'_, AppState>, party_type: String, party_id: i64) -> Cmd<trezqora_core::ageing::PartyBills> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::ageing::open_bills(ctx, &u, &party_type, party_id, &now_of(&g)).map_err(err)
}

/// EA-11: stock value per medicine (Owner only, checked in core).
#[tauri::command]
pub async fn rpt_stock_value(state: State<'_, AppState>) -> Cmd<trezqora_core::bookreports::StockValue> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::bookreports::stock_value(ctx, &u, &now_of(&g)).map_err(err)
}

/// EA-11: purchases (GRNs and credit notes) in shop days (Owner only, checked in core).
#[tauri::command]
pub async fn rpt_purchases(state: State<'_, AppState>, from: String, to: String) -> Cmd<trezqora_core::bookreports::PurchaseReport> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::bookreports::purchase_report(ctx, &u, &from, &to, &now_of(&g)).map_err(err)
}

/// EA-11: refill reminders that are due (pos_sale or Owner, checked in core).
#[tauri::command]
pub async fn rpt_refills_due(state: State<'_, AppState>, within_days: i64) -> Cmd<Vec<trezqora_core::bookreports::RefillRow>> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::bookreports::refills_due(ctx, &u, within_days, &now_of(&g)).map_err(err)
}

#[tauri::command]
pub async fn rpt_dashboard(state: State<'_, AppState>) -> Cmd<trezqora_core::reports::Dashboard> {
    let g = lock(&state)?;
    let (ctx, u) = td_ctx(&g)?;
    trezqora_core::reports::dashboard(ctx, &u, &now_of(&g)).map_err(err)
}
