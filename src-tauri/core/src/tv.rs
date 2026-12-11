//! TV01 Compliance & Granular Rights (Blueprint 4 TV01, Stage 6): cashier accounts and rights, DRAP/FBR/SRB
//! switches, the FBR offline queue (no live sending), and the narcotics and recall reports.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{self, AuthUser, Permissions, Role};
use crate::drug::require_primary;
use crate::expiry::local_date;
use crate::ids::next_id;
use crate::pdf::{self, Line};
use crate::util::add_secs;
use crate::{perms, CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn keep_auth(e: &CoreError) -> bool {
    matches!(e, CoreError::Auth(_))
}

/// Owner + Owner PIN + primary counter, all inside one savepoint. The PIN check's failure counter persists.
fn owner_pin_write<T>(
    ctx: &CoreContext,
    u: &AuthUser,
    pin: &str,
    action: &str,
    reference: &str,
    now: &str,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    perms::owner_write(ctx, u, action)?;
    require_primary(&ctx.conn, &ctx.env)?;
    crate::db::posting(&ctx.conn, &ctx.env, now, keep_auth, || {
        auth::approve_with_owner_pin(&ctx.conn, &ctx.env, u.id, pin, action, reference, now)?;
        f()
    })
}

// ------------------------------------------------------------------ pharmacy profile

/// The pharmacy's own identity, printed at the top and bottom of customer bills (existing `app_settings` columns).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyProfile {
    pub name: String,
    /// Tagline or branch; stored as `receipt_header`.
    #[serde(default)]
    pub tagline: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub drug_license_no: String,
    #[serde(default)]
    pub ntn_strn: String,
    /// Stored as `receipt_footer`.
    #[serde(default)]
    pub footer: String,
}

/// Readable by any signed-in user (it is printed on every bill).
pub fn get_profile(ctx: &CoreContext) -> Result<PharmacyProfile> {
    Ok(ctx.conn.query_row(
        "SELECT pharmacy_name, receipt_header, pharmacy_address, pharmacy_phone, drap_license_no, ntn_strn, receipt_footer
         FROM app_settings WHERE id = 1",
        [],
        |r| {
            Ok(PharmacyProfile {
                name: r.get(0)?,
                tagline: r.get(1)?,
                address: r.get(2)?,
                phone: r.get(3)?,
                drug_license_no: r.get(4)?,
                ntn_strn: r.get(5)?,
                footer: r.get(6)?,
            })
        },
    )?)
}

/// One printable line: the thermal printer prints Latin text only, so anything else is refused, not turned into "?".
fn bill_line(label: &str, value: &str, max: usize) -> Result<String> {
    let t = value.trim();
    if t.len() > max || !t.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        return Err(CoreError::Invalid(format!(
            "{label}: one line of English letters, digits and punctuation, at most {max} characters"
        )));
    }
    Ok(t.to_string())
}

/// Owner + Owner PIN + primary counter; audit-logged. Reaches other counters through the existing settings sync.
pub fn set_profile(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &PharmacyProfile, now: &str) -> Result<PharmacyProfile> {
    let p = PharmacyProfile {
        name: bill_line("pharmacy name", &input.name, 80)?,
        tagline: bill_line("tagline", &input.tagline, 120)?,
        address: bill_line("address", &input.address, 200)?,
        phone: bill_line("phone", &input.phone, 40)?,
        drug_license_no: bill_line("drug licence number", &input.drug_license_no, 60)?,
        ntn_strn: bill_line("NTN/STRN", &input.ntn_strn, 60)?,
        footer: bill_line("footer", &input.footer, 200)?,
    };
    if p.name.is_empty() {
        return Err(CoreError::Invalid("pharmacy name is required".into()));
    }
    owner_pin_write(ctx, u, owner_pin, "PHARMACY_PROFILE_SET", "app_settings", now, || {
        ctx.conn.execute(
            "UPDATE app_settings SET pharmacy_name = ?1, receipt_header = ?2, pharmacy_address = ?3, pharmacy_phone = ?4,
                drap_license_no = ?5, ntn_strn = ?6, receipt_footer = ?7 WHERE id = 1",
            params![p.name, p.tagline, p.address, p.phone, p.drug_license_no, p.ntn_strn, p.footer],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "PHARMACY_PROFILE_SET",
            Some(u.id),
            "app_settings",
            &serde_json::to_string(&p)?,
            now,
        )?;
        Ok(())
    })?;
    get_profile(ctx)
}

// ------------------------------------------------------------------ users and rights

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub full_name: String,
    pub role: String,
    pub permissions: Permissions,
    pub is_active: bool,
    pub locked_until: Option<String>,
    pub entity_version: i64,
}

pub fn list_users(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<UserRow>> {
    perms::owner(u, "user management")?;
    let mut st = ctx.conn.prepare(
        "SELECT id, username, full_name, role, permissions_json, is_active, locked_until, entity_version FROM users ORDER BY role DESC, username",
    )?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, i64>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, username, full_name, role, pj, active, locked_until, entity_version) = row?;
        out.push(UserRow {
            id,
            username,
            full_name,
            role,
            permissions: serde_json::from_str(&pj)?,
            is_active: active == 1,
            locked_until,
            entity_version,
        });
    }
    Ok(out)
}

fn cashier(conn: &Connection, id: i64) -> Result<String> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT role, username FROM users WHERE id = ?1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    match row {
        Some((role, name)) if role == "CASHIER" => Ok(name),
        Some(_) => Err(CoreError::Invalid("the Owner account always holds every right".into())),
        None => Err(CoreError::Invalid("no such user".into())),
    }
}

fn valid_username(s: &str) -> Result<String> {
    let t = s.trim().to_string();
    if t.len() < 3 || t.len() > 32 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
        return Err(CoreError::Invalid("username: 3 to 32 letters, digits, dot or underscore".into()));
    }
    Ok(t)
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NewCashier {
    pub username: String,
    pub full_name: String,
    pub pin: String,
    #[serde(default)]
    pub permissions: Permissions,
}

pub fn create_cashier(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &NewCashier, now: &str) -> Result<UserRow> {
    let username = valid_username(&input.username)?;
    if input.full_name.trim().is_empty() || input.full_name.trim().len() > 80 {
        return Err(CoreError::Invalid("full name is required (max 80)".into()));
    }
    auth::validate_pin(Role::Cashier, &input.pin)?;
    let id = owner_pin_write(ctx, u, owner_pin, "USER_CREATE", &username, now, || {
        let taken: Option<i64> = ctx
            .conn
            .query_row("SELECT id FROM users WHERE username = ?1", params![username], |r| r.get(0))
            .optional()?;
        if taken.is_some() {
            return Err(CoreError::Invalid("this username is taken".into()));
        }
        let id = auth::create_user(
            &ctx.conn,
            ctx.env.counter_id,
            &username,
            &input.full_name,
            Role::Cashier,
            &input.pin,
            now,
        )?;
        let pj = serde_json::to_string(&input.permissions)?;
        ctx.conn
            .execute("UPDATE users SET permissions_json = ?1 WHERE id = ?2", params![pj, id])?;
        audit::log(&ctx.conn, &ctx.env, "USER_CREATED", Some(u.id), &username, &pj, now)?;
        Ok(id)
    })?;
    get_user(&ctx.conn, id)
}

pub fn get_user(conn: &Connection, id: i64) -> Result<UserRow> {
    let (username, full_name, role, pj, active, locked_until, entity_version): (String, String, String, String, i64, Option<String>, i64) =
        conn.query_row(
            "SELECT username, full_name, role, permissions_json, is_active, locked_until, entity_version FROM users WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("no such user".into()))?;
    Ok(UserRow {
        id,
        username,
        full_name,
        role,
        permissions: serde_json::from_str(&pj)?,
        is_active: active == 1,
        locked_until,
        entity_version,
    })
}

/// Sets a cashier's rights (Owner PIN, audit-logged with the full new set). Cost/profit stay hidden regardless.
pub fn set_permissions(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, user_id: i64, p: &Permissions, now: &str) -> Result<UserRow> {
    let name = cashier(&ctx.conn, user_id)?;
    owner_pin_write(ctx, u, owner_pin, "PERMISSIONS_SET", &name, now, || {
        let pj = serde_json::to_string(p)?;
        ctx.conn.execute(
            "UPDATE users SET permissions_json = ?1, entity_version = entity_version + 1 WHERE id = ?2",
            params![pj, user_id],
        )?;
        audit::log(&ctx.conn, &ctx.env, "PERMISSIONS_SET", Some(u.id), &name, &pj, now)?;
        Ok(())
    })?;
    get_user(&ctx.conn, user_id)
}

pub fn set_user_active(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, user_id: i64, active: bool, now: &str) -> Result<UserRow> {
    let name = cashier(&ctx.conn, user_id)?;
    owner_pin_write(ctx, u, owner_pin, "USER_ACTIVE_SET", &name, now, || {
        ctx.conn.execute(
            "UPDATE users SET is_active = ?1, entity_version = entity_version + 1 WHERE id = ?2",
            params![active as i64, user_id],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            if active { "USER_ACTIVATED" } else { "USER_DEACTIVATED" },
            Some(u.id),
            &name,
            "",
            now,
        )?;
        Ok(())
    })?;
    get_user(&ctx.conn, user_id)
}

pub fn reset_cashier_pin(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, user_id: i64, new_pin: &str, now: &str) -> Result<()> {
    let name = cashier(&ctx.conn, user_id)?;
    auth::validate_pin(Role::Cashier, new_pin)?;
    owner_pin_write(ctx, u, owner_pin, "CASHIER_PIN_RESET", &name, now, || {
        auth::set_pin(&ctx.conn, user_id, Role::Cashier, new_pin)?;
        ctx.conn.execute(
            "UPDATE users SET entity_version = entity_version + 1 WHERE id = ?1",
            params![user_id],
        )?;
        audit::log(&ctx.conn, &ctx.env, "CASHIER_PIN_RESET", Some(u.id), &name, "", now)?;
        Ok(())
    })
}

// ------------------------------------------------------------------ compliance switches

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Compliance {
    pub drap_2d_enabled: bool,
    pub fbr_pos_enabled: bool,
    pub srb_tax_enabled: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ComplianceView {
    pub switches: Compliance,
    pub fbr_pending: i64,
    pub fbr_last_error: String,
    /// Always false in this build: no FBR transport is configured.
    pub fbr_transport_configured: bool,
    /// True only when the licence has the FBR module AND an FBR connector exists (never in this build).
    pub fbr_can_enable: bool,
    /// Short English reason shown when `fbr_can_enable` is false; empty otherwise.
    pub fbr_unavailable_reason: String,
}

/// Why FBR cannot be switched from OFF to ON, or `None` when it can (Owner decision 11 Dec 2026). Both the FBR
/// licence module and a real FBR connector are required; no connector exists in this build.
fn fbr_enable_blocked(ctx: &CoreContext) -> Option<&'static str> {
    if !ctx.license.ent.allows(crate::entitlement::Module::Fbr) {
        Some("Not available: FBR is not included in this licence.")
    } else if !crate::test_seams::fbr_connector_available() {
        Some("Not available: this version has no FBR connection.")
    } else {
        None
    }
}

pub fn get_compliance(ctx: &CoreContext, u: &AuthUser) -> Result<ComplianceView> {
    perms::owner(u, "compliance settings")?;
    let switches = ctx.conn.query_row(
        "SELECT drap_2d_enabled, fbr_pos_enabled, srb_tax_enabled FROM app_settings WHERE id = 1",
        [],
        |r| {
            Ok(Compliance {
                drap_2d_enabled: r.get::<_, i64>(0)? == 1,
                fbr_pos_enabled: r.get::<_, i64>(1)? == 1,
                srb_tax_enabled: r.get::<_, i64>(2)? == 1,
            })
        },
    )?;
    let fbr_pending: i64 = ctx.conn.query_row(
        "SELECT count(*) FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' AND status = 'PENDING'",
        [],
        |r| r.get(0),
    )?;
    let fbr_last_error: String = ctx
        .conn
        .query_row(
            "SELECT last_error FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' AND last_error <> '' ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default();
    Ok(ComplianceView {
        switches,
        fbr_pending,
        fbr_last_error,
        fbr_transport_configured: false,
        fbr_can_enable: fbr_enable_blocked(ctx).is_none(),
        fbr_unavailable_reason: fbr_enable_blocked(ctx).unwrap_or_default().to_string(),
    })
}

/// Owner PIN, primary only (settings sync from the primary). Each changed switch is audit-logged.
/// FBR OFF to ON is refused unless `fbr_enable_blocked` allows it; FBR ON to OFF and DRAP/SRB saves are never blocked.
pub fn set_compliance(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, c: &Compliance, now: &str) -> Result<ComplianceView> {
    owner_pin_write(ctx, u, owner_pin, "COMPLIANCE_SET", "", now, || {
        let fbr_was_on: i64 = ctx
            .conn
            .query_row("SELECT fbr_pos_enabled FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
        if c.fbr_pos_enabled && fbr_was_on != 1 {
            if let Some(why) = fbr_enable_blocked(ctx) {
                return Err(CoreError::Invalid(format!("FBR cannot be switched on. {why}")));
            }
        }
        ctx.conn.execute(
            "UPDATE app_settings SET drap_2d_enabled = ?1, fbr_pos_enabled = ?2, srb_tax_enabled = ?3 WHERE id = 1",
            params![c.drap_2d_enabled as i64, c.fbr_pos_enabled as i64, c.srb_tax_enabled as i64],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "COMPLIANCE_SET",
            Some(u.id),
            "",
            &format!(
                "drap_2d={} fbr_pos={} srb_tax={}",
                c.drap_2d_enabled as i64, c.fbr_pos_enabled as i64, c.srb_tax_enabled as i64
            ),
            now,
        )?;
        Ok(())
    })?;
    get_compliance(ctx, u)
}

// ------------------------------------------------------------------ FBR offline queue (no live sending)

/// Called inside the sale transaction. With FBR on, the invoice is marked PENDING and one queue job is added
/// (idempotent per invoice). With FBR off nothing happens and the invoice stays NOT_REQUIRED.
pub fn fbr_on_sale(conn: &Connection, invoice_id: i64, invoice_number: &str, now: &str) -> Result<()> {
    let on: i64 = conn.query_row("SELECT fbr_pos_enabled FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    if on != 1 {
        return Ok(());
    }
    conn.execute(
        "UPDATE sales_invoices SET fbr_status = 'PENDING' WHERE id = ?1 AND fbr_status = 'NOT_REQUIRED'",
        params![invoice_id],
    )?;
    let exists: Option<i64> = conn
        .query_row(
            "SELECT id FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' AND json_extract(payload_json, '$.invoice_id') = ?1",
            params![invoice_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        let counter_no: i64 = conn.query_row("SELECT self_counter_id FROM lan_local WHERE id = 1", [], |r| r.get(0))?;
        let id = next_id(conn, "offline_job_queue", counter_no)?;
        let payload = serde_json::json!({"invoice_id": invoice_id, "invoice_number": invoice_number}).to_string();
        conn.execute(
            "INSERT INTO offline_job_queue(id, job_type, payload_json, status, next_attempt_at, created_at) VALUES (?1, 'FBR_INVOICE_SUBMIT', ?2, 'PENDING', ?3, ?3)",
            params![id, payload, now],
        )?;
    }
    Ok(())
}

/// Where an FBR invoice would be sent. Only `NotConfigured` exists in this build (Owner decision 2026-12-07).
pub trait FbrTransport {
    /// Returns the FBR invoice number on success.
    fn submit(&self, invoice_number: &str) -> std::result::Result<String, String>;
}

pub struct NotConfigured;

impl FbrTransport for NotConfigured {
    fn submit(&self, _invoice_number: &str) -> std::result::Result<String, String> {
        Err("FBR POS integration is not configured (needs FBR POS ID and token)".into())
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FbrRun {
    pub attempted: usize,
    pub submitted: usize,
    pub still_pending: usize,
}

/// Backoff: 1, 2, 4 ... minutes, capped at 60.
fn backoff_secs(attempts: i64) -> i64 {
    60 * (1i64 << attempts.clamp(0, 6)).min(60)
}

/// Tries every due job once. A failure keeps the job PENDING with the next attempt scheduled; jobs never vanish.
pub fn fbr_process_due(conn: &Connection, t: &dyn FbrTransport, now: &str) -> Result<FbrRun> {
    let jobs: Vec<(i64, String, i64)> = {
        let mut st = conn.prepare(
            "SELECT id, payload_json, attempts FROM offline_job_queue
             WHERE job_type = 'FBR_INVOICE_SUBMIT' AND status = 'PENDING' AND next_attempt_at <= ?1 ORDER BY id LIMIT 100",
        )?;
        let rows = st.query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let mut run = FbrRun::default();
    for (id, payload, attempts) in jobs {
        run.attempted += 1;
        let v: serde_json::Value = serde_json::from_str(&payload)?;
        let number = v.get("invoice_number").and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let inv_id = v.get("invoice_id").and_then(|x| x.as_i64()).unwrap_or(0);
        let result = t.submit(&number);
        crate::db::atomic(
            conn,
            |_| false,
            || {
                match &result {
                    Ok(fbr_no) => {
                        conn.execute("UPDATE offline_job_queue SET status = 'COMPLETED', attempts = attempts + 1, last_error = '' WHERE id = ?1 AND status = 'PENDING'", params![id])?;
                        conn.execute(
                        "UPDATE sales_invoices SET fbr_status = 'SUBMITTED', fbr_invoice_no = ?1 WHERE id = ?2 AND fbr_status = 'PENDING'",
                        params![fbr_no, inv_id],
                    )?;
                    }
                    Err(e) => {
                        let next = add_secs(now, backoff_secs(attempts))?;
                        let msg: String = e.chars().take(300).collect();
                        conn.execute(
                            "UPDATE offline_job_queue SET attempts = attempts + 1, last_error = ?1, next_attempt_at = ?2 WHERE id = ?3",
                            params![msg, next, id],
                        )?;
                    }
                }
                Ok(())
            },
        )?;
        if result.is_ok() {
            run.submitted += 1;
        } else {
            run.still_pending += 1;
        }
    }
    Ok(run)
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FbrJob {
    pub id: i64,
    pub invoice_number: String,
    pub status: String,
    pub attempts: i64,
    pub next_attempt_at: String,
    pub last_error: String,
}

pub fn fbr_queue(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<FbrJob>> {
    perms::owner(u, "FBR queue")?;
    let mut st = ctx.conn.prepare(
        "SELECT id, COALESCE(json_extract(payload_json, '$.invoice_number'), ''), status, attempts, next_attempt_at, last_error
         FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' ORDER BY id DESC LIMIT 200",
    )?;
    let rows = st.query_map([], |r| {
        Ok(FbrJob {
            id: r.get(0)?,
            invoice_number: r.get(1)?,
            status: r.get(2)?,
            attempts: r.get(3)?,
            next_attempt_at: r.get(4)?,
            last_error: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// ------------------------------------------------------------------ reports (DRAP)

fn reports_dir(ctx: &CoreContext) -> PathBuf {
    ctx.paths.data_dir.join("Reports")
}

fn tz(conn: &Connection) -> Result<String> {
    Ok(conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?)
}

fn check_range(from: &str, to: &str) -> Result<()> {
    crate::util::parse_date(from)?;
    crate::util::parse_date(to)?;
    if from > to {
        return Err(CoreError::Invalid("the start date is after the end date".into()));
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NarcoticsRow {
    pub local_date: String,
    pub medicine: String,
    pub batch_number: String,
    pub entry_type: String,
    pub ref_number: String,
    pub qty_in_ea: i64,
    pub qty_out_ea: i64,
    pub running_balance_ea: i64,
    pub patient_name: String,
    pub doctor_name: String,
    pub prescription_ref: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Report<T> {
    pub rows: Vec<T>,
    pub pdf_path: String,
}

/// Narcotics register (Owner only) between two local dates, with the running balance per medicine.
pub fn narcotics_report(ctx: &CoreContext, u: &AuthUser, from: &str, to: &str, write_pdf: bool) -> Result<Report<NarcoticsRow>> {
    perms::owner(u, "narcotics report")?;
    check_range(from, to)?;
    let zone = tz(&ctx.conn)?;
    let mut st = ctx.conn.prepare(
        "SELECT v.created_at, m.brand_name || ' ' || m.strength, b.batch_number, v.entry_type, v.ref_number, v.qty_in_ea, v.qty_out_ea,
                v.running_balance_ea, n.patient_name, n.doctor_name, n.prescription_ref
         FROM v_narcotics_balance v JOIN narcotics_register n ON n.id = v.id JOIN medicines m ON m.id = v.medicine_id
         JOIN stock_batches b ON b.id = v.batch_id
         ORDER BY m.brand_name, v.medicine_id, v.created_at, n.counter_id, v.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            NarcoticsRow {
                local_date: String::new(),
                medicine: r.get(1)?,
                batch_number: r.get(2)?,
                entry_type: r.get(3)?,
                ref_number: r.get(4)?,
                qty_in_ea: r.get(5)?,
                qty_out_ea: r.get(6)?,
                running_balance_ea: r.get(7)?,
                patient_name: r.get(8)?,
                doctor_name: r.get(9)?,
                prescription_ref: r.get(10)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (utc, mut n) = row?;
        let d = local_date(&utc, &zone)?;
        if d.as_str() >= from && d.as_str() <= to {
            n.local_date = d;
            out.push(n);
        }
    }
    let mut pdf_path = String::new();
    if write_pdf {
        let mut lines = vec![
            Line::bold("NARCOTICS REGISTER", 14),
            Line::plain(format!("Period {from} to {to}   Generated by TREZQORA")),
            Line::plain(""),
            Line::bold(
                format!(
                    "{}{}{}{}{}{}{}",
                    pdf::col("Date", 11),
                    pdf::col("Medicine", 22),
                    pdf::col("Batch", 10),
                    pdf::col("Type", 9),
                    pdf::col("In", 6),
                    pdf::col("Out", 6),
                    pdf::col("Bal", 7)
                ),
                9,
            ),
        ];
        for n in &out {
            lines.push(Line::plain(format!(
                "{}{}{}{}{}{}{}",
                pdf::col(&n.local_date, 11),
                pdf::col(&n.medicine, 22),
                pdf::col(&n.batch_number, 10),
                pdf::col(&n.entry_type, 9),
                pdf::col(&n.qty_in_ea.to_string(), 6),
                pdf::col(&n.qty_out_ea.to_string(), 6),
                pdf::col(&n.running_balance_ea.to_string(), 7)
            )));
            if n.entry_type == "SALE" {
                lines.push(Line::plain(format!(
                    "    {} | Dr {} | Rx {} | {}",
                    n.patient_name, n.doctor_name, n.prescription_ref, n.ref_number
                )));
            }
        }
        if out.is_empty() {
            lines.push(Line::plain("No entries in this period."));
        }
        let dir = reports_dir(ctx);
        std::fs::create_dir_all(&dir)?;
        let p = dir.join(format!("NARCOTICS-{from}-to-{to}.pdf"));
        std::fs::write(&p, pdf::build(&lines))?;
        pdf_path = p.display().to_string();
    }
    Ok(Report { rows: out, pdf_path })
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecallRow {
    pub recall_ref: String,
    pub local_date: String,
    pub medicine: String,
    pub batch_number: String,
    pub reason: String,
    pub stock_left_ea: i64,
    pub sold_ea: i64,
    pub invoices: i64,
}

/// DRAP recall report (Owner only): every recall with stock still held and quantity already sold.
pub fn recall_report(ctx: &CoreContext, u: &AuthUser, write_pdf: bool) -> Result<Report<RecallRow>> {
    perms::owner(u, "recall report")?;
    let zone = tz(&ctx.conn)?;
    let mut st = ctx.conn.prepare(
        "SELECT r.recall_ref, r.created_at, m.brand_name || ' ' || m.strength, r.batch_number, r.reason,
            COALESCE((SELECT SUM(b.remaining_ea) FROM stock_batches b WHERE b.medicine_id = r.medicine_id AND b.batch_number = r.batch_number), 0),
            COALESCE((SELECT SUM(si.sold_ea - si.returned_ea) FROM sales_items si JOIN stock_batches b ON b.id = si.batch_id
                      WHERE b.medicine_id = r.medicine_id AND b.batch_number = r.batch_number), 0),
            (SELECT count(DISTINCT si.invoice_id) FROM sales_items si JOIN stock_batches b ON b.id = si.batch_id
                      WHERE b.medicine_id = r.medicine_id AND b.batch_number = r.batch_number)
         FROM batch_recalls r JOIN medicines m ON m.id = r.medicine_id ORDER BY r.created_at DESC, r.id DESC",
    )?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(1)?,
            RecallRow {
                recall_ref: r.get(0)?,
                local_date: String::new(),
                medicine: r.get(2)?,
                batch_number: r.get(3)?,
                reason: r.get(4)?,
                stock_left_ea: r.get(5)?,
                sold_ea: r.get(6)?,
                invoices: r.get(7)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (utc, mut rr) = row?;
        rr.local_date = local_date(&utc, &zone)?;
        out.push(rr);
    }
    let mut pdf_path = String::new();
    if write_pdf {
        let mut lines = vec![
            Line::bold("DRAP RECALL REPORT", 14),
            Line::plain("Generated by TREZQORA"),
            Line::plain(""),
            Line::bold(
                format!(
                    "{}{}{}{}{}{}",
                    pdf::col("Date", 11),
                    pdf::col("Recall", 12),
                    pdf::col("Medicine", 24),
                    pdf::col("Batch", 12),
                    pdf::col("Stock", 8),
                    pdf::col("Sold", 8)
                ),
                9,
            ),
        ];
        for r in &out {
            lines.push(Line::plain(format!(
                "{}{}{}{}{}{}",
                pdf::col(&r.local_date, 11),
                pdf::col(&r.recall_ref, 12),
                pdf::col(&r.medicine, 24),
                pdf::col(&r.batch_number, 12),
                pdf::col(&r.stock_left_ea.to_string(), 8),
                pdf::col(&r.sold_ea.to_string(), 8)
            )));
            lines.push(Line::plain(format!("    Reason: {}  ({} invoice(s))", r.reason, r.invoices)));
        }
        if out.is_empty() {
            lines.push(Line::plain("No recalls recorded."));
        }
        let dir = reports_dir(ctx);
        std::fs::create_dir_all(&dir)?;
        let p = dir.join("RECALLS.pdf");
        std::fs::write(&p, pdf::build(&lines))?;
        pdf_path = p.display().to_string();
    }
    Ok(Report { rows: out, pdf_path })
}
