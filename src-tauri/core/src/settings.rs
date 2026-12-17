//! Settings module (R1, F-03): the per-counter hardware and backup settings that had no way to change after the
//! first-run wizard (printer, paper width, network printer address, USB/sync backup folders) plus the FBR POS ID.
//! Owner + Owner PIN, one savepoint with the posting guard, audit-logged. None of these columns is a "behavioural"
//! setting (tax, currency, receipt language stay setup/licence-driven) and none of them syncs between counters.
//! The shop timezone is the one shop-wide (synced) value here; it is editable by the Owner only (R1 follow-up).
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{self, AuthUser};
use crate::backup::{self, ProbeResult};
use crate::{perms, CoreError, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HardwareSettings {
    /// Windows printer name; empty = the Windows default printer.
    pub printer_name: String,
    /// USB (spooler), COM (spooler) or NETWORK (raw TCP, port 9100 unless given).
    pub printer_connection: String,
    /// NETWORK: `host` or `host:port`. COM: `COM3`. USB: unused.
    pub printer_address: String,
    pub paper_width_mm: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    /// Empty = the default folder on this PC's data drive (a backup there protects against mistakes, not a dead disk).
    pub local_dir: String,
    /// USB drive or other removable/secondary folder; used when present.
    pub usb_drive: String,
    /// A folder synced elsewhere (OneDrive, Google Drive, a network share).
    pub sync_folder: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub hardware: HardwareSettings,
    pub backup: BackupSettings,
    pub fbr_pos_id: String,
    pub fbr_pos_enabled: bool,
    /// Always false in this build: invoices are queued locally but never sent to FBR (Owner decision 2026-12-07).
    pub fbr_connected: bool,
    pub counter_code: String,
    /// IANA name of the shop timezone (shop-wide, synced) and the names the Owner may pick.
    pub timezone: String,
    pub supported_timezones: Vec<String>,
    /// The folder a backup uses when `local_dir` is empty or its drive is missing.
    pub default_backup_dir: String,
    pub data_dir: String,
    /// F4: a non-Owner's supplier return above this paid value (paisa) needs the Owner PIN. This counter only.
    pub supplier_return_pin_above_paisa: i64,
    /// EA-24: when true the POS also refuses stock with 30 days or less to expiry. Default false. This counter only.
    pub block_near_expiry_sale: bool,
}

fn keep_auth(e: &CoreError) -> bool {
    matches!(e, CoreError::Auth(_))
}

/// Owner session + Owner PIN + licence/clock guard, inside one savepoint; the failed-PIN counter persists. Unlike the
/// shop-wide Owner writes this does not need the primary counter: these settings belong to the counter they are set on.
fn owner_pin_local<T>(ctx: &CoreContext, u: &AuthUser, pin: &str, action: &str, now: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    perms::owner_write(ctx, u, action)?;
    crate::db::posting(&ctx.conn, &ctx.env, now, keep_auth, || {
        auth::approve_with_owner_pin(&ctx.conn, &ctx.env, u.id, pin, action, "", now)?;
        f()
    })
}

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::Invalid(msg.into())
}

fn clean(label: &str, value: &str, max: usize) -> Result<String> {
    let t = value.trim();
    if t.chars().count() > max || t.chars().any(|c| c.is_control()) {
        return Err(bad(format!("{label}: at most {max} characters, no control characters")));
    }
    Ok(t.to_string())
}

/// `host` or `host:port`; host letters/digits/dots/dashes (or an IPv6 literal in brackets), port 1-65535.
fn valid_net_address(a: &str) -> bool {
    let (host, port) = match a.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') && p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h, Some(p)),
        _ => (a, None),
    };
    if let Some(p) = port {
        match p.parse::<u32>() {
            Ok(n) if (1..=65_535).contains(&n) => {}
            _ => return false,
        }
    }
    let host = host.trim_start_matches('[').trim_end_matches(']');
    !host.is_empty() && host.len() <= 100 && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

pub fn validate_hardware(h: &HardwareSettings) -> Result<HardwareSettings> {
    let printer_name = clean("printer name", &h.printer_name, 120)?;
    let conn = h.printer_connection.trim().to_ascii_uppercase();
    if !["USB", "COM", "NETWORK"].contains(&conn.as_str()) {
        return Err(bad("printer connection must be USB, COM or NETWORK"));
    }
    if ![58, 80].contains(&h.paper_width_mm) {
        return Err(bad("paper width must be 58 or 80 mm"));
    }
    let raw_addr = clean("printer address", &h.printer_address, 100)?;
    let printer_address = match conn.as_str() {
        "NETWORK" => {
            if !valid_net_address(&raw_addr) {
                return Err(bad("a network printer needs an address like 192.168.1.50 or 192.168.1.50:9100"));
            }
            raw_addr
        }
        "COM" => {
            let up = raw_addr.to_ascii_uppercase();
            let digits = up.strip_prefix("COM").unwrap_or("");
            if digits.is_empty() || digits.len() > 3 || !digits.chars().all(|c| c.is_ascii_digit()) {
                return Err(bad("a COM printer needs a port name like COM3"));
            }
            up
        }
        _ => String::new(),
    };
    Ok(HardwareSettings {
        printer_name,
        printer_connection: conn,
        printer_address,
        paper_width_mm: h.paper_width_mm,
    })
}

/// True when `p` is `dir` or lies inside it. Windows paths are case-insensitive and accept `/` as well as `\`, so on
/// Windows both sides are normalised first (`Path::starts_with` would treat `...\DATA\x` as outside `...\data`).
fn is_inside(p: &Path, dir: &Path) -> bool {
    #[cfg(windows)]
    {
        windows_inside(&p.to_string_lossy(), &dir.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        p.starts_with(dir)
    }
}

/// The Windows rule as a pure string function so it is tested on every platform.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_inside(p: &str, dir: &str) -> bool {
    fn norm(x: &str) -> String {
        let x = x.replace('/', "\\");
        let x = x.strip_prefix("\\\\?\\").unwrap_or(&x);
        x.trim_end_matches('\\').to_lowercase()
    }
    let (p, d) = (norm(p), norm(dir));
    !d.is_empty() && (p == d || p.starts_with(&format!("{d}\\")))
}

fn clean_dir(label: &str, v: &str, data_dir: &Path) -> Result<String> {
    let t = clean(label, v, 260)?;
    if t.is_empty() {
        return Ok(t);
    }
    let p = Path::new(&t);
    if !p.is_absolute() {
        return Err(bad(format!("{label}: enter a full folder path such as E:\\TrezqoraBackups")));
    }
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(bad(format!("{label}: the path must not contain '..'")));
    }
    if is_inside(p, data_dir) {
        return Err(bad(format!(
            "{label}: backups must not be stored inside the application data folder, they would be lost with it"
        )));
    }
    Ok(t)
}

pub fn validate_backup(b: &BackupSettings, data_dir: &Path) -> Result<BackupSettings> {
    Ok(BackupSettings {
        local_dir: clean_dir("local backup folder", &b.local_dir, data_dir)?,
        usb_drive: clean_dir("USB backup folder", &b.usb_drive, data_dir)?,
        sync_folder: clean_dir("synced backup folder", &b.sync_folder, data_dir)?,
    })
}

pub fn validate_fbr_pos_id(id: &str) -> Result<String> {
    let t = id.trim();
    if t.len() > 40 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(bad("FBR POS ID: letters, digits, '-' and '_' only, at most 40 characters"));
    }
    Ok(t.to_string())
}

pub fn get(ctx: &CoreContext, u: &AuthUser) -> Result<SettingsView> {
    perms::owner(u, "settings")?;
    let v = ctx.conn.query_row(
        "SELECT printer_name, printer_connection, printer_address, paper_width_mm, backup_local_dir, backup_usb_drive,
                backup_sync_folder, fbr_pos_id, fbr_pos_enabled, timezone, supplier_return_pin_above_paisa,
                block_near_expiry_sale
         FROM app_settings WHERE id = 1",
        [],
        |r| {
            Ok(SettingsView {
                hardware: HardwareSettings {
                    printer_name: r.get(0)?,
                    printer_connection: r.get(1)?,
                    printer_address: r.get(2)?,
                    paper_width_mm: r.get(3)?,
                },
                backup: BackupSettings {
                    local_dir: r.get(4)?,
                    usb_drive: r.get(5)?,
                    sync_folder: r.get(6)?,
                },
                fbr_pos_id: r.get(7)?,
                fbr_pos_enabled: r.get::<_, i64>(8)? == 1,
                fbr_connected: false,
                counter_code: String::new(),
                timezone: r.get(9)?,
                supported_timezones: crate::expiry::FIXED_ZONES.iter().map(|(n, _)| (*n).to_string()).collect(),
                default_backup_dir: String::new(),
                data_dir: String::new(),
                supplier_return_pin_above_paisa: r.get(10)?,
                block_near_expiry_sale: r.get::<_, i64>(11)? == 1,
            })
        },
    )?;
    Ok(SettingsView {
        counter_code: ctx.env.counter_code.clone(),
        default_backup_dir: ctx.paths.fallback_backup_dir.display().to_string(),
        data_dir: ctx.paths.data_dir.display().to_string(),
        ..v
    })
}

pub fn set_hardware(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &HardwareSettings, now: &str) -> Result<SettingsView> {
    let h = validate_hardware(input)?;
    owner_pin_local(ctx, u, owner_pin, "SETTINGS_HARDWARE_SET", now, || {
        ctx.conn.execute(
            "UPDATE app_settings SET printer_name = ?1, printer_connection = ?2, printer_address = ?3, paper_width_mm = ?4 WHERE id = 1",
            params![h.printer_name, h.printer_connection, h.printer_address, h.paper_width_mm],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_HARDWARE_SET",
            Some(u.id),
            &ctx.env.counter_code,
            &serde_json::to_string(&h)?,
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}

pub fn set_backup(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &BackupSettings, now: &str) -> Result<SettingsView> {
    let b = validate_backup(input, &ctx.paths.data_dir)?;
    owner_pin_local(ctx, u, owner_pin, "SETTINGS_BACKUP_SET", now, || {
        ctx.conn.execute(
            "UPDATE app_settings SET backup_local_dir = ?1, backup_usb_drive = ?2, backup_sync_folder = ?3 WHERE id = 1",
            params![b.local_dir, b.usb_drive, b.sync_folder],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_BACKUP_SET",
            Some(u.id),
            &ctx.env.counter_code,
            &serde_json::to_string(&b)?,
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}

/// The FBR POS ID is only stored: nothing is sent to FBR in this build (`SettingsView::fbr_connected` stays false).
pub fn set_fbr_pos_id(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, id: &str, now: &str) -> Result<SettingsView> {
    let id = validate_fbr_pos_id(id)?;
    owner_pin_local(ctx, u, owner_pin, "SETTINGS_FBR_POS_ID_SET", now, || {
        ctx.conn
            .execute("UPDATE app_settings SET fbr_pos_id = ?1 WHERE id = 1", params![id])?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_FBR_POS_ID_SET",
            Some(u.id),
            &ctx.env.counter_code,
            &id,
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}

/// F4: the supplier-return value above which a non-Owner needs the Owner PIN. Owner + Owner PIN, audit-logged with the
/// old and new value; whole paisa, 0 or more (0 = every paid return by a non-Owner needs the PIN).
pub fn set_supplier_return_pin_limit(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, paisa: i64, now: &str) -> Result<SettingsView> {
    if paisa < 0 {
        return Err(bad("the supplier return limit cannot be below 0"));
    }
    owner_pin_local(ctx, u, owner_pin, "SETTINGS_SUPPLIER_RETURN_PIN_LIMIT_SET", now, || {
        let old = crate::returns::pin_limit_paisa(&ctx.conn)?;
        ctx.conn.execute(
            "UPDATE app_settings SET supplier_return_pin_above_paisa = ?1 WHERE id = 1",
            params![paisa],
        )?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_SUPPLIER_RETURN_PIN_LIMIT_SET",
            Some(u.id),
            &ctx.env.counter_code,
            &format!("{old} -> {paisa} paisa"),
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}

/// EA-24: switches the optional block of near-expiry sales (30 days or less left) on or off for this counter. Owner +
/// Owner PIN, audit-logged with the old and new state. FEFO and the hard block of expired batches do not change.
pub fn set_near_expiry_block(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, on: bool, now: &str) -> Result<SettingsView> {
    owner_pin_local(ctx, u, owner_pin, "SETTINGS_NEAR_EXPIRY_BLOCK_SET", now, || {
        let old: i64 = ctx
            .conn
            .query_row("SELECT block_near_expiry_sale FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
        ctx.conn.execute(
            "UPDATE app_settings SET block_near_expiry_sale = ?1 WHERE id = 1",
            params![i64::from(on)],
        )?;
        let word = |b: bool| if b { "ON" } else { "OFF" };
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_NEAR_EXPIRY_BLOCK_SET",
            Some(u.id),
            &ctx.env.counter_code,
            &format!("{} -> {}", word(old == 1), word(on)),
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}

/// "Test backup folders": checks every destination a backup would use right now. Owner only, creates no backup.
pub fn test_backup_folders(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Vec<ProbeResult>> {
    perms::owner(u, "the backup test")?;
    Ok(backup::probe_dirs(&ctx.backup_dirs()?, now))
}

/// "Test print": a short ESC/POS page that shows the paper width and the connection in use. It carries the Pharmacy
/// Profile name only (never the software vendor's name) and is not a sale: no invoice number, no ledger, no chain row.
pub fn test_print_bytes(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<(crate::print::PrinterSetup, Vec<u8>)> {
    perms::owner(u, "the printer test")?;
    let setup = crate::print::setup(&ctx.conn)?;
    let (name, width): (String, i64) =
        ctx.conn
            .query_row("SELECT pharmacy_name, paper_width_mm FROM app_settings WHERE id = 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    let cols = if width == 58 { 32 } else { 48 };
    let how = if setup.connection == "NETWORK" {
        format!("NETWORK {}", setup.address)
    } else if setup.name.trim().is_empty() {
        format!("{} (Windows default printer)", setup.connection)
    } else {
        format!("{} {}", setup.connection, setup.name)
    };
    Ok((setup, crate::receipt::test_page(&name, cols, &how, now)))
}

/// Exact IANA name from the supported fixed-offset list. No trimming tricks: surrounding spaces are refused.
pub fn validate_timezone(tz: &str) -> Result<String> {
    if crate::expiry::FIXED_ZONES.iter().any(|(n, _)| *n == tz) {
        return Ok(tz.to_string());
    }
    Err(bad(format!(
        "timezone must be one of the supported IANA names without daylight saving ({}); zones that change their clock \
         twice a year are not supported by this build",
        crate::expiry::FIXED_ZONES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
    )))
}

/// Shop timezone (shop-wide, reaches other counters through the settings sync). Owner + Owner PIN + primary counter.
/// Every attempt is audit-logged: a change records old value, new value and actor (the row carries the UTC time); a
/// wrong PIN records `SETTINGS_TIMEZONE_PIN_FAILED` and the lockout counter still advances. Refused while any shift is
/// open so one shift can never straddle two day boundaries. Stored timestamps are UTC and are never rewritten:
/// only how local days (reports, day-end, expiry, FEFO) are cut changes, from the moment of the change.
pub fn set_timezone(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, tz: &str, now: &str) -> Result<SettingsView> {
    let new = validate_timezone(tz)?;
    perms::owner_write(ctx, u, "SETTINGS_TIMEZONE_SET")?;
    crate::drug::require_primary(&ctx.conn, &ctx.env)?;
    crate::db::posting(&ctx.conn, &ctx.env, now, keep_auth, || {
        let old: String = ctx
            .conn
            .query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
        if let Err(e) = auth::approve_with_owner_pin(&ctx.conn, &ctx.env, u.id, owner_pin, "SETTINGS_TIMEZONE_SET", "", now) {
            if matches!(e, CoreError::Auth(_)) {
                audit::log(
                    &ctx.conn,
                    &ctx.env,
                    "SETTINGS_TIMEZONE_PIN_FAILED",
                    Some(u.id),
                    "app_settings",
                    &serde_json::json!({ "old": old, "attempted": new }).to_string(),
                    now,
                )?;
            }
            return Err(e);
        }
        if old == new {
            return Ok(());
        }
        let open: i64 = ctx
            .conn
            .query_row("SELECT count(*) FROM shifts WHERE status = 'OPEN'", [], |r| r.get(0))?;
        if open > 0 {
            return Err(bad("close every open shift before changing the timezone"));
        }
        ctx.conn
            .execute("UPDATE app_settings SET timezone = ?1 WHERE id = 1", params![new])?;
        audit::log(
            &ctx.conn,
            &ctx.env,
            "SETTINGS_TIMEZONE_SET",
            Some(u.id),
            "app_settings",
            &serde_json::json!({ "old": old, "new": new, "actor": u.id, "at_utc": now }).to_string(),
            now,
        )?;
        Ok(())
    })?;
    get(ctx, u)
}
