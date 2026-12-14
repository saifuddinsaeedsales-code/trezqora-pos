//! Application assembly: first-time setup, boot, rehost, renewal, Owner PIN recovery, clock unlock.
use crate::anchor::{self, AnchorData};
use crate::audit::{self, Env};
use crate::auth::{self, Role};
use crate::backup::{self, BackupDirs};
use crate::chain::ChainKey;
use crate::clock::{self, ClockState};
use crate::crypto::{hkdf32, open, random_bytes, seal};
use crate::db::{self, DbKey};
use crate::entitlement::{self, Module};
use crate::index::MedicineIndex;
use crate::keyring::Keyring;
use crate::license::{self, LicenseInfo, LicenseState};
use crate::machine::{HardwareProbe, MachineId};
use crate::recovery::{self, Purpose};
use crate::util::{date_part, Clock};
use crate::{migrations, CoreError, Result};
use ed25519_dalek::VerifyingKey;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    /// Folder for the external anchor (e.g. %PROGRAMDATA%\TREZQORA).
    pub anchor_dir: PathBuf,
    /// Backup fallback (e.g. %LOCALAPPDATA%\TREZQORA\Backups).
    pub fallback_backup_dir: PathBuf,
}

impl AppPaths {
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("trezqora.db")
    }
    pub fn keyring_path(&self) -> PathBuf {
        self.data_dir.join("keyring.json")
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }
}

pub fn is_initialized(paths: &AppPaths) -> bool {
    // EA-05: `keyring.json.bak` alone (keyring.json lost to a power cut) still counts; `Keyring::load` falls back to it.
    (paths.keyring_path().exists() || crate::keyring::bak_path(&paths.keyring_path()).exists()) && paths.db_path().exists()
}

/// EA-36: a restore cut by a power failure can leave the previous database / keyring renamed `*.pre-restore-<time>`
/// with no live database. Returns the message to show instead of the First-Time Wizard, or `None` when the folder
/// is set up or holds no such leftovers.
pub fn interrupted_restore(paths: &AppPaths) -> Option<String> {
    if is_initialized(paths) {
        return None;
    }
    let mut found: Vec<String> = std::fs::read_dir(&paths.data_dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("trezqora.pre-restore-") || n.starts_with("keyring.pre-restore-"))
        .collect();
    if found.is_empty() {
        return None;
    }
    found.sort();
    Some(format!(
        "A restore was interrupted (for example by a power cut). The previous data is kept in the data folder ({}). Run Restore from backup again with the same backup file and recovery code. Do not set this computer up as new.",
        found.join(", ")
    ))
}

#[derive(Deserialize, Clone, Debug)]
pub struct SetupInput {
    pub license_key: String,
    pub pharmacy_name: String,
    #[serde(default)]
    pub pharmacy_address: String,
    #[serde(default)]
    pub pharmacy_phone: String,
    pub owner_username: String,
    pub owner_full_name: String,
    pub owner_pin: String,
    #[serde(default)]
    pub printer_name: String,
    #[serde(default = "default_conn")]
    pub printer_connection: String,
    #[serde(default)]
    pub printer_address: String,
    #[serde(default = "default_paper")]
    pub paper_width_mm: i64,
    #[serde(default)]
    pub receipt_header: String,
    #[serde(default)]
    pub receipt_footer: String,
    #[serde(default = "default_lang")]
    pub receipt_language: String,
    #[serde(default)]
    pub backup_local_dir: String,
    #[serde(default)]
    pub backup_usb_drive: String,
    #[serde(default)]
    pub backup_sync_folder: String,
}
fn default_conn() -> String {
    "USB".into()
}
fn default_paper() -> i64 {
    80
}
/// LD-4 (R1): new installs print English-only receipts. The stored setting is unchanged for existing installs.
fn default_lang() -> String {
    "EN".into()
}

#[derive(Serialize, Clone, Debug)]
pub struct SetupResult {
    pub recovery_code: String,
    pub machine_id: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct AppStatus {
    pub initialized: bool,
    pub machine_id: String,
    pub plan: String,
    pub license_state: String,
    pub license_days_left: i64,
    pub clock_state: String,
    pub posting_allowed: bool,
    pub entitlements: entitlement::EntitlementView,
    /// The shop timezone (Settings, Owner-PIN controlled): every time shown to the user is cut in it.
    pub shop_timezone: String,
}

/// Everything the running app needs. Holds secrets in memory only as long as the process runs.
pub struct CoreContext {
    pub conn: Connection,
    pub env: Env,
    pub db_key: DbKey,
    pub keyring: Keyring,
    pub paths: AppPaths,
    pub machine: MachineId,
    pub license: LicenseInfo,
    pub clock_state: ClockState,
    /// In-memory medicine/barcode index (kept in sync by `td`).
    pub index: MedicineIndex,
    /// F5 (C2): set when `app_settings.tax_inclusive` disagrees with the licence tax mode. Evaluated at start-up
    /// (`open_app`) and after each LAN sync round; while set, pricing is refused. The setting is never changed.
    pub tax_mode_mismatch: std::cell::Cell<bool>,
}

/// F5 (C2) audit event: pricing is refused because the stored tax mode disagrees with the licence.
pub const TAX_MODE_MISMATCH_EVENT: &str = "PRICING_REFUSED_TAX_MODE_MISMATCH";

/// F5 (C2): `Some(detail)` when the stored `app_settings.tax_inclusive` is not what the licence `tax_mode` requires
/// (INCLUSIVE = 1, EXCLUSIVE = 0). An unknown licence tax mode counts as a mismatch (fail closed). Pure read.
pub fn tax_mode_mismatch(conn: &Connection, licence_tax_mode: &str) -> Result<Option<String>> {
    let stored: i64 = conn.query_row("SELECT tax_inclusive FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let required = match licence_tax_mode {
        "INCLUSIVE" => Some(1),
        "EXCLUSIVE" => Some(0),
        _ => None,
    };
    Ok((required != Some(stored))
        .then(|| format!("stored setting tax_inclusive = {stored}, licence tax_mode = {licence_tax_mode}; the setting was not changed")))
}

fn secrets_key(db_key: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(hkdf32(db_key, None, b"TREZQORA_SECRETS_V1"))
}

/// Seals a 32-byte secret under the DB-derived secrets key; `label` is bound as associated data.
pub(crate) fn seal_secret(db_key: &[u8; 32], label: &str, secret: &[u8; 32]) -> Result<Vec<u8>> {
    seal(&secrets_key(db_key), label.as_bytes(), secret)
}

pub(crate) fn open_secret(db_key: &[u8; 32], label: &str, sealed: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let plain = Zeroizing::new(open(&secrets_key(db_key), label.as_bytes(), sealed)?);
    let arr = <[u8; 32]>::try_from(plain.as_slice()).map_err(|_| CoreError::Crypto(format!("{label} is damaged")))?;
    Ok(Zeroizing::new(arr))
}

/// Reads a named 32-byte secret from the `secrets` table.
pub(crate) fn load_secret(conn: &Connection, db_key: &[u8; 32], name: &str) -> Result<Zeroizing<[u8; 32]>> {
    let sealed: Vec<u8> = conn.query_row("SELECT value_enc FROM secrets WHERE name = ?1", params![name], |r| r.get(0))?;
    open_secret(db_key, name, &sealed)
}

fn load_chain_secret(conn: &Connection, db_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
    load_secret(conn, db_key, "chain_master_secret")
}

/// This installation's own counter (id, code). Counter 1 unless it joined a shop as a secondary (Stage 6).
pub fn self_counter(conn: &Connection) -> Result<(i64, String)> {
    Ok(conn.query_row(
        "SELECT c.id, c.counter_code FROM lan_local l JOIN counters c ON c.id = l.self_counter_id WHERE l.id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn state_text(s: LicenseState) -> &'static str {
    match s {
        LicenseState::Valid => "VALID",
        LicenseState::ExpiringSoon => "EXPIRING_SOON",
        LicenseState::Grace => "GRACE",
        LicenseState::Blocked => "BLOCKED",
    }
}

fn require(cond: bool, msg: &str) -> Result<()> {
    if cond {
        Ok(())
    } else {
        Err(CoreError::Invalid(msg.into()))
    }
}

/// First-Time Wizard (30 s): license, pharmacy, counter C1, chain secret, Owner account, printer, backup paths.
pub fn first_time_setup(
    paths: &AppPaths,
    input: &SetupInput,
    probe: &dyn HardwareProbe,
    pk: &VerifyingKey,
    clock: &dyn Clock,
) -> Result<(CoreContext, SetupResult)> {
    require(!is_initialized(paths), "this computer is already set up")?;
    if let Some(m) = interrupted_restore(paths) {
        return Err(CoreError::Invalid(m));
    }
    require(!input.pharmacy_name.trim().is_empty(), "pharmacy name is required")?;
    require(
        !input.owner_username.trim().is_empty() && !input.owner_full_name.trim().is_empty(),
        "owner name and username are required",
    )?;
    require(
        ["USB", "COM", "NETWORK"].contains(&input.printer_connection.as_str()),
        "printer connection must be USB, COM or NETWORK",
    )?;
    require([58, 80].contains(&input.paper_width_mm), "paper width must be 58 or 80 mm")?;
    require(
        ["EN", "EN_ROMAN_UR"].contains(&input.receipt_language.as_str()),
        "receipt language must be EN or EN_ROMAN_UR",
    )?;
    auth::validate_pin(Role::Owner, &input.owner_pin)?;

    let now = clock.now_utc();
    let machine = MachineId::from_parts(&probe.probe());
    let info = license::verify_license(pk, &input.license_key, &machine, date_part(&now))?;
    let existing = anchor::read_all(&anchor::stores(&paths.anchor_dir)).ok().and_then(|c| c.data);
    anchor::check_trial(existing.as_ref(), &info.payload.plan)?;
    entitlement::check_fresh(existing.as_ref().and_then(|a| a.highest_issued_at.as_deref()), &info)?;
    if !info.allows_posting() {
        return Err(license::LicenseError::BadPlan.into());
    }

    std::fs::create_dir_all(&paths.data_dir)?;
    let (keyring, master, recovery_code) = Keyring::create(&machine)?;
    let chain_secret = Zeroizing::new(random_bytes::<32>());

    let result = (|| -> Result<Connection> {
        let mut conn = db::open(&paths.db_path(), &master)?;
        migrations::run(&mut conn, &|| Ok(()))?;
        let env = Env {
            chain_key: ChainKey::derive(&chain_secret),
            counter_id: 1,
            counter_code: "C1".into(),
        };
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary, last_seen_at) VALUES (1, 'C1', ?1, 'Main Counter', 1, ?2)",
            params![machine.to_string(), now],
        )?;
        tx.execute(
            "INSERT INTO app_settings(id, pharmacy_name, pharmacy_address, pharmacy_phone, printer_name, printer_connection, printer_address, paper_width_mm,
                receipt_header, receipt_footer, receipt_language, backup_local_dir, backup_usb_drive, backup_sync_folder, is_initialized, created_at)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14)",
            params![
                input.pharmacy_name.trim(), input.pharmacy_address, input.pharmacy_phone, input.printer_name, input.printer_connection,
                input.printer_address, input.paper_width_mm, input.receipt_header, input.receipt_footer, input.receipt_language,
                input.backup_local_dir, input.backup_usb_drive, input.backup_sync_folder, now
            ],
        )?;
        tx.execute(
            "INSERT INTO license_state(id, machine_id, license_key_b64, plan_tier, max_counters, expiry_date, highest_tx_timestamp, last_verified_timestamp, clock_state, lock_state)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?6, 'OK', 'NONE')",
            params![machine.to_string(), input.license_key.trim(), info.payload.plan, info.payload.max_counters, info.payload.expiry_date, now],
        )?;
        tx.execute(
            "INSERT INTO secrets(name, value_enc, created_at) VALUES ('chain_master_secret', ?1, ?2)",
            params![seal_secret(&master, "chain_master_secret", &chain_secret)?, now],
        )?;
        let owner_id = auth::create_user(
            &tx,
            1,
            &input.owner_username,
            &input.owner_full_name,
            Role::Owner,
            &input.owner_pin,
            &now,
        )?;
        audit::log(
            &tx,
            &env,
            "SETUP_COMPLETE",
            Some(owner_id),
            "C1",
            &format!("plan {} machine {}", info.payload.plan, machine),
            &now,
        )?;
        if info.ent.explicit {
            // The licence fixes the first-run time zone (one of the contract zones, all supported fixed-offset zones).
            tx.execute("UPDATE app_settings SET timezone = ?1 WHERE id = 1", params![info.ent.timezone])?;
        }
        entitlement::record_apply(&tx, &env, &info, "SETUP", &now)?;
        tx.commit()?;
        Ok(conn)
    })();
    let conn = match result {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(paths.db_path());
            for ext in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", paths.db_path().display()));
            }
            return Err(e);
        }
    };
    keyring.save(&paths.keyring_path())?;
    // A later anchor left by an earlier install of this PC is kept (deleting the DB must not rewind the guard).
    anchor::write_all(
        &anchor::stores(&paths.anchor_dir),
        &AnchorData {
            highest_tx_timestamp: anchor::reconcile_highest(&now, existing.as_ref())?,
            trial_started: (info.payload.plan == "TRIAL_7D")
                .then(|| now.clone())
                .or(existing.as_ref().and_then(|a| a.trial_started.clone())),
            counter: existing.as_ref().map_or(1, |a| a.counter + 1),
            highest_issued_at: entitlement::later(
                existing.as_ref().and_then(|a| a.highest_issued_at.as_deref()),
                Some(&info.payload.issued_at),
            ),
        },
    )?;
    let ctx = CoreContext {
        conn,
        env: Env {
            chain_key: ChainKey::derive(&chain_secret),
            counter_id: 1,
            counter_code: "C1".into(),
        },
        db_key: master,
        keyring,
        paths: paths.clone(),
        machine: machine.clone(),
        license: info,
        clock_state: ClockState::Ok,
        index: MedicineIndex::new(),
        tax_mode_mismatch: std::cell::Cell::new(false),
    };
    Ok((
        ctx,
        SetupResult {
            recovery_code,
            machine_id: machine.to_string(),
        },
    ))
}

#[derive(Deserialize, Clone, Debug)]
pub struct JoinInput {
    /// This computer's own machine-bound license (Owner decision 2026-12-07: one license per counter PC).
    pub license_key: String,
    #[serde(default)]
    pub counter_name: String,
}

/// Sets up this computer as a secondary counter from a pairing grant (Blueprint 1.7). The DB gets its own random
/// master key and recovery code; users, medicines and settings arrive with the first sync.
pub fn join_setup(
    paths: &AppPaths,
    input: &JoinInput,
    grant: &crate::lan::JoinGrant,
    probe: &dyn HardwareProbe,
    pk: &VerifyingKey,
    clock: &dyn Clock,
) -> Result<(CoreContext, SetupResult)> {
    require(!is_initialized(paths), "this computer is already set up")?;
    require(grant.counter_id > 1, "bad pairing grant")?;
    let now = clock.now_utc();
    let machine = MachineId::from_parts(&probe.probe());
    let info = license::verify_license(pk, &input.license_key, &machine, date_part(&now))?;
    let existing = anchor::read_all(&anchor::stores(&paths.anchor_dir)).ok().and_then(|c| c.data);
    anchor::check_trial(existing.as_ref(), &info.payload.plan)?;
    entitlement::check_fresh(existing.as_ref().and_then(|a| a.highest_issued_at.as_deref()), &info)?;
    // One shop, one profile: a secondary whose licence is for a different mode, currency or tax mode is refused.
    let shop_profile = entitlement::grant_profile(&grant.entitlement_profile);
    if info.ent.profile() != shop_profile {
        return Err(license::LicenseError::EntitlementMismatch(format!(
            "this shop is {shop_profile} but this computer's licence is {}",
            info.ent.profile()
        ))
        .into());
    }
    if !info.allows_posting() {
        return Err(license::LicenseError::BadPlan.into());
    }
    let chain_secret = grant.chain_master_secret()?;
    let lan_secret = grant.lan_shared_secret()?;
    std::fs::create_dir_all(&paths.data_dir)?;
    let (keyring, master, recovery_code) = Keyring::create(&machine)?;
    let env = || Env {
        chain_key: ChainKey::derive(&chain_secret),
        counter_id: grant.counter_id,
        counter_code: grant.counter_code.clone(),
    };
    let name = if input.counter_name.trim().is_empty() {
        grant.counter_code.clone()
    } else {
        input.counter_name.trim().to_string()
    };
    let result = (|| -> Result<Connection> {
        let mut conn = db::open(&paths.db_path(), &master)?;
        migrations::run(&mut conn, &|| Ok(()))?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary, last_seen_at) VALUES (1, ?1, ?2, 'Main Counter', 1, ?3)",
            params![grant.primary_counter_code, grant.primary_machine_id, now],
        )?;
        tx.execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary, paired_at, last_seen_at) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![grant.counter_id, grant.counter_code, machine.to_string(), name, now],
        )?;
        tx.execute(
            "INSERT INTO app_settings(id, pharmacy_name, is_initialized, created_at) VALUES (1, ?1, 1, ?2)",
            params![grant.pharmacy_name, now],
        )?;
        tx.execute(
            "INSERT INTO license_state(id, machine_id, license_key_b64, plan_tier, max_counters, expiry_date, highest_tx_timestamp, last_verified_timestamp, clock_state, lock_state)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?6, 'OK', 'NONE')",
            params![machine.to_string(), input.license_key.trim(), info.payload.plan, info.payload.max_counters, info.payload.expiry_date, now],
        )?;
        tx.execute(
            "INSERT INTO secrets(name, value_enc, created_at) VALUES ('chain_master_secret', ?1, ?2), ('lan_shared_secret', ?3, ?2)",
            params![
                seal_secret(&master, "chain_master_secret", &chain_secret)?,
                now,
                seal_secret(&master, "lan_shared_secret", &lan_secret)?
            ],
        )?;
        tx.execute(
            "UPDATE lan_local SET self_counter_id = ?1, lan_enabled = 1 WHERE id = 1",
            params![grant.counter_id],
        )?;
        audit::log(
            &tx,
            &env(),
            "COUNTER_JOINED",
            None,
            &grant.counter_code,
            &format!("{name} joined; machine {machine}"),
            &now,
        )?;
        entitlement::record_apply(&tx, &env(), &info, "JOIN", &now)?;
        tx.commit()?;
        Ok(conn)
    })();
    let conn = match result {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(paths.db_path());
            for ext in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", paths.db_path().display()));
            }
            return Err(e);
        }
    };
    keyring.save(&paths.keyring_path())?;
    // A later anchor left by an earlier install of this PC is kept (deleting the DB must not rewind the guard).
    anchor::write_all(
        &anchor::stores(&paths.anchor_dir),
        &AnchorData {
            highest_tx_timestamp: anchor::reconcile_highest(&now, existing.as_ref())?,
            trial_started: (info.payload.plan == "TRIAL_7D")
                .then(|| now.clone())
                .or(existing.as_ref().and_then(|a| a.trial_started.clone())),
            counter: existing.as_ref().map_or(1, |a| a.counter + 1),
            highest_issued_at: entitlement::later(
                existing.as_ref().and_then(|a| a.highest_issued_at.as_deref()),
                Some(&info.payload.issued_at),
            ),
        },
    )?;
    let ctx = CoreContext {
        conn,
        env: env(),
        db_key: master,
        keyring,
        paths: paths.clone(),
        machine: machine.clone(),
        license: info,
        clock_state: ClockState::Ok,
        index: MedicineIndex::new(),
        tax_mode_mismatch: std::cell::Cell::new(false),
    };
    Ok((
        ctx,
        SetupResult {
            recovery_code,
            machine_id: machine.to_string(),
        },
    ))
}

/// Normal boot. `Err(HardwareMismatch)` means this is a different computer: use `rehost` with the recovery code.
pub fn open_app(paths: &AppPaths, probe: &dyn HardwareProbe, pk: &VerifyingKey, clock: &dyn Clock) -> Result<CoreContext> {
    require(is_initialized(paths), "TREZQORA is not set up on this computer")?;
    let now = clock.now_utc();
    let machine = MachineId::from_parts(&probe.probe());
    let mut keyring = Keyring::load(&paths.keyring_path())?;
    let (master, fully_matched) = keyring.unwrap_hw(&machine)?;
    if !fully_matched {
        keyring.rewrap_hw(&machine, &master)?; // a hardware part changed: refresh wraps so future boots stay fast
        keyring.save(&paths.keyring_path())?;
    }
    let mut conn = db::open(&paths.db_path(), &master)?;
    let db_path = paths.db_path();
    migrations::run(&mut conn, &|| conn_checkpoint_copy(&db_path, &master, &now))?;
    let secret = load_chain_secret(&conn, &master)?;
    let (counter_id, counter_code) = self_counter(&conn)?;
    let env = Env {
        chain_key: ChainKey::derive(&secret),
        counter_id,
        counter_code,
    };

    let (key_b64, expiry): (String, String) =
        conn.query_row("SELECT license_key_b64, expiry_date FROM license_state WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let _ = expiry;
    let license = license::verify_license(pk, &key_b64, &machine, date_part(&now))?;
    // R2-A: an installation that predates the entitlement state (or lost the row) gets it from the verified licence.
    let ent_state = match entitlement::load_state(&conn)? {
        Some(st) => st,
        None => {
            entitlement::record_apply(&conn, &env, &license, "BOOT", &now)?;
            entitlement::load_state(&conn)?.ok_or_else(|| CoreError::Invalid("entitlement state was not written".into()))?
        }
    };

    // Effective anchor = the later of the DB and every external store (file + registry mirror, audit fix 3b).
    let stores = anchor::stores(&paths.anchor_dir);
    let combined = anchor::read_all(&stores)?;
    let anchor_data = combined.data.clone();
    let anchor_tampered = !combined.tampered.is_empty();
    let check = clock::apply(&conn, &now, anchor_data.as_ref().map(|a| a.highest_tx_timestamp.as_str()))?;
    let mut state = check.state;
    if anchor_tampered && state != ClockState::Locked {
        conn.execute(
            "UPDATE license_state SET clock_state = 'LOCKED', lock_state = 'CLOCK_TAMPER' WHERE id = 1",
            [],
        )?;
        audit::log(
            &conn,
            &env,
            "ANCHOR_TAMPERED",
            None,
            "",
            &format!("external anchor failed its integrity check: {}", combined.tampered.join(", ")),
            &now,
        )?;
        state = ClockState::Locked;
    } else if check.changed() {
        audit::log(
            &conn,
            &env,
            &format!("CLOCK_{}", check.state.as_str()),
            None,
            "",
            &format!("highest {} now {}", check.highest_tx, now),
            &now,
        )?;
    }
    if !anchor_tampered {
        if anchor_data.is_none() {
            // Every external copy is gone on an installed PC (PROPOSED: recreate from the DB value and record it;
            // a legitimate new-PC restore also lands here, so this does not lock).
            audit::log(
                &conn,
                &env,
                "ANCHOR_MISSING",
                None,
                "",
                &format!(
                    "no external anchor ({}); recreated from the database value",
                    combined.missing.join(", ")
                ),
                &now,
            )?;
        }
        anchor::write_all(
            &stores,
            &AnchorData {
                highest_tx_timestamp: check.highest_tx.clone(),
                trial_started: anchor_data.as_ref().and_then(|a| a.trial_started.clone()),
                highest_issued_at: entitlement::later(
                    anchor_data.as_ref().and_then(|a| a.highest_issued_at.as_deref()),
                    Some(&ent_state.highest_issued_at),
                ),
                counter: anchor_data.map_or(1, |a| a.counter + 1),
            },
        )?;
    }
    let index = MedicineIndex::load(&conn)?;
    let ctx = CoreContext {
        conn,
        env,
        db_key: master,
        keyring,
        paths: paths.clone(),
        machine,
        license,
        clock_state: state,
        index,
        tax_mode_mismatch: std::cell::Cell::new(false),
    };
    // F5 (C2): the start-up tax-mode consistency check. The app still opens (reading, reports, backup, export).
    ctx.check_tax_mode(&now)?;
    Ok(ctx)
}

/// Verified pre-migration safety copy of the encrypted database file (refuses the migration if it fails).
/// `migrations::run` checkpoints the WAL first, so the main file holds every committed row. The copy is opened
/// with the same key and must pass `quick_check`. Rollback path: each migration runs in its own transaction, and
/// this copy (`trezqora.premigrate-<utc>`) can be put back in place of `trezqora.db` by hand.
pub fn conn_checkpoint_copy(db_path: &Path, key: &[u8; 32], now: &str) -> Result<()> {
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect();
    let dest = db_path.with_extension(format!("premigrate-{stamp}"));
    std::fs::copy(db_path, &dest)?;
    let (a, b) = (std::fs::metadata(db_path)?.len(), std::fs::metadata(&dest)?.len());
    let check = (|| -> Result<String> {
        let c = db::open(&dest, key)?;
        Ok(c.query_row("PRAGMA quick_check", [], |r| r.get(0))?)
    })();
    if a != b || !matches!(check.as_deref(), Ok("ok")) {
        return Err(CoreError::Invalid("pre-migration backup verification failed".into()));
    }
    Ok(())
}

/// R2-A: raises the external anchor's `highest_issued_at` after a key was applied. Best effort and never lowers a
/// store: a missing or tampered anchor is recreated or reported at the next boot, exactly like the clock anchor.
fn note_issued(paths: &AppPaths, issued_at: &str) {
    let stores = anchor::stores(&paths.anchor_dir);
    let Ok(c) = anchor::read_all(&stores) else {
        return;
    };
    if !c.tampered.is_empty() {
        return;
    }
    if let Some(mut d) = c.data {
        d.highest_issued_at = entitlement::later(d.highest_issued_at.as_deref(), Some(issued_at));
        let _ = anchor::write_all(&stores, &d);
    }
}

/// Moves an installation to a new computer: needs the Owner recovery code and a license issued for the NEW machine.
pub fn rehost(
    paths: &AppPaths,
    recovery_code: &str,
    new_license_key: &str,
    probe: &dyn HardwareProbe,
    pk: &VerifyingKey,
    clock: &dyn Clock,
) -> Result<()> {
    let now = clock.now_utc();
    let machine = MachineId::from_parts(&probe.probe());
    let mut keyring = Keyring::load(&paths.keyring_path())?;
    let master = keyring.unwrap_recovery(recovery_code)?;
    let info = license::verify_license(pk, new_license_key, &machine, date_part(&now))?;
    let mut conn = db::open(&paths.db_path(), &master)?;
    let db_path = paths.db_path();
    migrations::run(&mut conn, &|| conn_checkpoint_copy(&db_path, &master, &now))?;
    let secret = load_chain_secret(&conn, &master)?;
    let (counter_id, counter_code) = self_counter(&conn)?;
    let env = Env {
        chain_key: ChainKey::derive(&secret),
        counter_id,
        counter_code: counter_code.clone(),
    };
    let anchor_hi = anchor::read_all(&anchor::stores(&paths.anchor_dir))
        .ok()
        .and_then(|c| c.data)
        .and_then(|a| a.highest_issued_at);
    entitlement::check_apply(&conn, anchor_hi.as_deref(), &info)?;
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE counters SET machine_id = ?1 WHERE id = ?2",
        params![machine.to_string(), counter_id],
    )?;
    tx.execute(
        "UPDATE license_state SET machine_id = ?1, license_key_b64 = ?2, plan_tier = ?3, max_counters = ?4, expiry_date = ?5, lock_state = 'NONE' WHERE id = 1",
        params![machine.to_string(), new_license_key.trim(), info.payload.plan, info.payload.max_counters, info.payload.expiry_date],
    )?;
    audit::log(&tx, &env, "REHOST", None, &counter_code, &format!("moved to {machine}"), &now)?;
    entitlement::record_apply(&tx, &env, &info, "REHOST", &now)?;
    tx.commit()?;
    note_issued(paths, &info.payload.issued_at);
    keyring.rewrap_hw(&machine, &master)?;
    keyring.save(&paths.keyring_path())?;
    Ok(())
}

impl CoreContext {
    pub fn now(&self, clock: &dyn Clock) -> String {
        clock.now_utc()
    }

    /// Blocks new postings when the license grace ended or the clock is locked. Reads stay available.
    pub fn ensure_posting_allowed(&self) -> Result<()> {
        clock::ensure_posting_allowed(self.clock_state)?;
        if !self.license.allows_posting() {
            return Err(CoreError::PostingBlocked("license expired; enter a renewal key".into()));
        }
        Ok(())
    }

    /// F5 (C2): re-reads the stored tax mode and compares it with the licence. When a mismatch is first seen in this
    /// session, writes one `PRICING_REFUSED_TAX_MODE_MISMATCH` audit row. Never changes `app_settings`.
    pub fn check_tax_mode(&self, now: &str) -> Result<()> {
        let found = tax_mode_mismatch(&self.conn, &self.license.ent.tax_mode)?;
        let was = self.tax_mode_mismatch.replace(found.is_some());
        if let (Some(detail), false) = (found, was) {
            crate::db::atomic(
                &self.conn,
                |_| false,
                || audit::log(&self.conn, &self.env, TAX_MODE_MISMATCH_EVENT, None, "", &detail, now),
            )?;
        }
        Ok(())
    }

    /// F5 (C2): pricing (quote and post) is refused while the stored tax mode disagrees with the licence.
    pub fn ensure_tax_mode_consistent(&self) -> Result<()> {
        if self.tax_mode_mismatch.get() {
            return Err(CoreError::PostingBlocked(format!(
                "pricing is refused: the shop's tax mode setting does not match the licence tax mode ({}). The Owner must contact the TREZQORA vendor; selling stays blocked until it is fixed.",
                self.license.ent.tax_mode
            )));
        }
        Ok(())
    }

    /// R2-A: a posting entry point of `module` is refused when the signed licence does not include it. Reading,
    /// exporting, backing up and restoring are never routed through this check, so data is never held hostage.
    pub fn ensure_module(&self, module: Module) -> Result<()> {
        if self.license.ent.allows(module) {
            Ok(())
        } else {
            Err(CoreError::PostingBlocked(format!(
                "{} is not included in this licence; your data stays readable and exportable. Contact your TREZQORA vendor to add it.",
                module.label()
            )))
        }
    }

    pub fn status(&self) -> AppStatus {
        AppStatus {
            initialized: true,
            machine_id: self.machine.to_string(),
            plan: self.license.payload.plan.clone(),
            license_state: state_text(self.license.state).into(),
            license_days_left: self.license.days_left,
            clock_state: self.clock_state.as_str().into(),
            posting_allowed: self.ensure_posting_allowed().is_ok(),
            entitlements: self.license.ent.view(),
            shop_timezone: String::new(),
        }
    }

    /// Status for the UI at `now` (audit fix B1): licence state and the posting guard are re-evaluated, so a
    /// long-running app shows the same answer that a posting would get.
    /// Moves the external anchors up to the database's `highest_tx_timestamp` (the app calls this about once a
    /// minute), so a database copy restored later in the day cannot rewind the guard to the boot-time value.
    /// Never lowers a store; leaves tampered stores for the next boot to report.
    pub fn refresh_anchor(&self) -> Result<()> {
        let stores = anchor::stores(&self.paths.anchor_dir);
        let combined = anchor::read_all(&stores)?;
        if !combined.tampered.is_empty() {
            return Ok(());
        }
        let db_highest: String = self
            .conn
            .query_row("SELECT highest_tx_timestamp FROM license_state WHERE id = 1", [], |r| r.get(0))?;
        let highest = anchor::reconcile_highest(&db_highest, combined.data.as_ref())?;
        if combined.data.as_ref().map(|a| a.highest_tx_timestamp.as_str()) == Some(highest.as_str()) && combined.missing.is_empty() {
            return Ok(());
        }
        anchor::write_all(
            &stores,
            &AnchorData {
                highest_tx_timestamp: highest,
                trial_started: combined.data.as_ref().and_then(|a| a.trial_started.clone()),
                highest_issued_at: combined.data.as_ref().and_then(|a| a.highest_issued_at.clone()),
                counter: combined.data.map_or(1, |a| a.counter),
            },
        )
    }

    pub fn status_at(&self, now: &str) -> AppStatus {
        let mut s = self.status();
        if let Ok((state, days)) = license::state_for(&self.license.payload.expiry_date, date_part(now)) {
            s.license_state = state_text(state).into();
            s.license_days_left = days;
        }
        s.posting_allowed = s.posting_allowed && crate::guard::check(&self.conn, now).is_ok();
        // M2: report the clock as of `now`, not the boot-time copy, so a mid-session rollback shows the same banner
        // the boot path shows. Same pure rule as boot (`clock::evaluate`); a boot-time LOCKED stays LOCKED.
        if self.clock_state != ClockState::Locked {
            let stored: Option<(String, String)> = self
                .conn
                .query_row(
                    "SELECT highest_tx_timestamp, clock_state FROM license_state WHERE id = 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            if let Some((highest, state)) = stored {
                if let Ok(c) = clock::evaluate(now, &highest, ClockState::parse(&state)) {
                    s.clock_state = c.state.as_str().into();
                }
            }
        }
        s.shop_timezone = self
            .conn
            .query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))
            .unwrap_or_else(|_| "Asia/Karachi".to_string());
        s
    }

    pub fn backup_dirs(&self) -> Result<BackupDirs> {
        let (l, u, s): (String, String, String) = self.conn.query_row(
            "SELECT backup_local_dir, backup_usb_drive, backup_sync_folder FROM app_settings WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let opt = |s: String| (!s.trim().is_empty()).then(|| PathBuf::from(s));
        Ok(BackupDirs {
            local_dir: opt(l),
            fallback_dir: self.paths.fallback_backup_dir.clone(),
            usb_dir: opt(u),
            sync_dir: opt(s),
        })
    }

    pub fn run_backup(&self, clock: &dyn Clock) -> Result<Vec<backup::BackupOutcome>> {
        let dirs = self.backup_dirs()?;
        backup::create_backup(
            &self.conn,
            &self.env,
            &self.db_key,
            &self.keyring,
            &dirs,
            &self.paths.tmp_dir(),
            &clock.now_utc(),
        )
    }

    /// Step 1 of an off-lock backup (R0, F-05): anchors and file name, under the application lock. Run the returned job's
    /// `execute()` WITHOUT the lock, then `finish_backup` under the lock again.
    pub fn prepare_backup(&self, trigger: &'static str, clock: &dyn Clock) -> Result<backup::BackupJob> {
        backup::prepare_job(
            trigger,
            &self.conn,
            &self.env,
            &self.paths.db_path(),
            &self.db_key,
            &self.keyring,
            self.backup_dirs()?,
            &self.paths.tmp_dir(),
            &clock.now_utc(),
        )
    }

    /// Step 3: log rows, failure audit row and safe retention, under the application lock.
    pub fn finish_backup(
        &self,
        job: &backup::BackupJob,
        outcomes: &[backup::BackupOutcome],
        clock: &dyn Clock,
    ) -> Result<backup::JobSummary> {
        job.finish(&self.conn, &self.env, outcomes, &clock.now_utc())
    }

    /// Is a scheduled backup due now (restart-, missed-slot- and failure-safe; see `backup_sched`)?
    pub fn backup_due(&self, clock: &dyn Clock) -> Result<crate::backup_sched::Due> {
        crate::backup_sched::decide(&self.conn, &clock.now_utc())
    }

    pub fn backup_status(&self, clock: &dyn Clock) -> Result<crate::backup_sched::BackupStatus> {
        crate::backup_sched::status(&self.conn, &self.backup_dirs()?, &self.paths.data_dir, &clock.now_utc())
    }

    /// Renewal key entry after the grace period (or early renewal).
    pub fn apply_renewal(&mut self, key: &str, pk: &VerifyingKey, clock: &dyn Clock) -> Result<()> {
        let now = clock.now_utc();
        let info = license::verify_license(pk, key, &self.machine, date_part(&now))?;
        let anchor_hi = anchor::read_all(&anchor::stores(&self.paths.anchor_dir))
            .ok()
            .and_then(|c| c.data)
            .and_then(|a| a.highest_issued_at);
        if let Err(e) = entitlement::check_apply(&self.conn, anchor_hi.as_deref(), &info) {
            let event = if matches!(e, CoreError::License(license::LicenseError::Replayed)) {
                "LICENSE_REPLAY_REFUSED"
            } else {
                "LICENSE_PROFILE_REFUSED"
            };
            // The refusal itself is recorded (and kept); the stored licence stays exactly as it was.
            let tx = self.conn.transaction()?;
            audit::log(
                &tx,
                &self.env,
                event,
                None,
                &info.payload.license_id,
                &format!("issued {}", info.payload.issued_at),
                &now,
            )?;
            tx.commit()?;
            return Err(e);
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE license_state SET license_key_b64 = ?1, plan_tier = ?2, max_counters = ?3, expiry_date = ?4 WHERE id = 1",
            params![key.trim(), info.payload.plan, info.payload.max_counters, info.payload.expiry_date],
        )?;
        audit::log(
            &tx,
            &self.env,
            "LICENSE_RENEWED",
            None,
            &info.payload.license_id,
            &info.payload.expiry_date,
            &now,
        )?;
        entitlement::record_apply(&tx, &self.env, &info, "RENEWAL", &now)?;
        tx.commit()?;
        note_issued(&self.paths, &info.payload.issued_at);
        self.license = info;
        Ok(())
    }

    /// Owner PIN recovery: vendor-signed single-use token, then the Owner chooses a new PIN immediately.
    pub fn reset_owner_pin(&mut self, token: &str, new_pin: &str, pk: &VerifyingKey, clock: &dyn Clock) -> Result<()> {
        let now = clock.now_utc();
        auth::validate_pin(Role::Owner, new_pin)?;
        let tx = self.conn.transaction()?;
        recovery::consume_token(&tx, pk, token, Purpose::OwnerPinReset, &self.machine, &now)?;
        let owner = auth::first_owner_id(&tx)?.ok_or_else(|| CoreError::Invalid("no active owner account".into()))?;
        auth::set_pin(&tx, owner, Role::Owner, new_pin)?;
        audit::log(&tx, &self.env, "OWNER_PIN_RESET", Some(owner), "", "reset with vendor token", &now)?;
        tx.commit()?;
        Ok(())
    }

    /// Clock unlock: Owner PIN + vendor CLOCK_UNLOCK token bound to a challenge nonce.
    pub fn unlock_clock(&mut self, owner_id: i64, owner_pin: &str, token: &str, pk: &VerifyingKey, clock: &dyn Clock) -> Result<()> {
        let now = clock.now_utc();
        // EA-33: the PIN check runs before the transaction, so a wrong PIN's failed-attempt count, lockout and audit
        // row are kept (inside `tx` they were rolled back with it, allowing endless guessing).
        auth::approve_with_owner_pin(&self.conn, &self.env, owner_id, owner_pin, "CLOCK_UNLOCK", "", &now)?;
        let tx = self.conn.transaction()?;
        recovery::consume_token(&tx, pk, token, Purpose::ClockUnlock, &self.machine, &now)?;
        clock::apply_unlock(&tx, &now)?;
        audit::log(&tx, &self.env, "CLOCK_UNLOCKED", Some(owner_id), "", "vendor token accepted", &now)?;
        tx.commit()?;
        self.clock_state = ClockState::Ok;
        Ok(())
    }

    /// The shop-wide chain master secret (shared with paired counters at pairing time).
    pub fn chain_master_secret(&self) -> Result<Zeroizing<[u8; 32]>> {
        load_chain_secret(&self.conn, &self.db_key)
    }

    pub fn challenge(&self, purpose: Purpose, clock: &dyn Clock) -> Result<String> {
        recovery::create_challenge(&self.conn, purpose, &clock.now_utc())
    }
}
