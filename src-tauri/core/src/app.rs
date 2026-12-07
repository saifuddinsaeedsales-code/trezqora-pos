//! Application assembly: first-time setup, boot, rehost, renewal, Owner PIN recovery, clock unlock.
use crate::anchor::{self, AnchorData};
use crate::audit::{self, Env};
use crate::auth::{self, Role};
use crate::backup::{self, BackupDirs};
use crate::chain::ChainKey;
use crate::clock::{self, ClockState};
use crate::crypto::{hkdf32, open, random_bytes, seal};
use crate::db::{self, DbKey};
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
    paths.keyring_path().exists() && paths.db_path().exists()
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
fn default_lang() -> String {
    "EN_ROMAN_UR".into()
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
}

fn secrets_key(db_key: &[u8; 32]) -> [u8; 32] {
    hkdf32(db_key, None, b"TREZQORA_SECRETS_V1")
}

fn load_chain_secret(conn: &Connection, db_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
    let sealed: Vec<u8> = conn.query_row("SELECT value_enc FROM secrets WHERE name = 'chain_master_secret'", [], |r| r.get(0))?;
    let plain = open(&secrets_key(db_key), b"chain_master_secret", &sealed)?;
    let arr = <[u8; 32]>::try_from(plain.as_slice()).map_err(|_| CoreError::Crypto("chain secret is damaged".into()))?;
    Ok(Zeroizing::new(arr))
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
    let existing = anchor::read(&paths.anchor_dir).unwrap_or(None);
    anchor::check_trial(existing.as_ref(), &info.payload.plan)?;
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
            params![seal(&secrets_key(&master), b"chain_master_secret", chain_secret.as_slice())?, now],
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
    anchor::write(
        &paths.anchor_dir,
        &AnchorData {
            highest_tx_timestamp: now.clone(),
            trial_started: (info.payload.plan == "TRIAL_7D")
                .then(|| now.clone())
                .or(existing.and_then(|a| a.trial_started)),
            counter: 1,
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
    migrations::run(&mut conn, &|| conn_checkpoint_copy(&db_path, &now))?;
    let secret = load_chain_secret(&conn, &master)?;
    let counter_code: String = conn.query_row("SELECT counter_code FROM counters WHERE id = 1", [], |r| r.get(0))?;
    let env = Env {
        chain_key: ChainKey::derive(&secret),
        counter_id: 1,
        counter_code,
    };

    let (key_b64, expiry): (String, String) =
        conn.query_row("SELECT license_key_b64, expiry_date FROM license_state WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let _ = expiry;
    let license = license::verify_license(pk, &key_b64, &machine, date_part(&now))?;

    let (anchor_data, anchor_tampered) = match anchor::read(&paths.anchor_dir) {
        Ok(a) => (a, false),
        Err(_) => (None, true),
    };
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
            "external anchor file failed its integrity check",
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
        anchor::write(
            &paths.anchor_dir,
            &AnchorData {
                highest_tx_timestamp: check.highest_tx.clone(),
                trial_started: anchor_data.as_ref().and_then(|a| a.trial_started.clone()),
                counter: anchor_data.map_or(1, |a| a.counter + 1),
            },
        )?;
    }
    let index = MedicineIndex::load(&conn)?;
    Ok(CoreContext {
        conn,
        env,
        db_key: master,
        keyring,
        paths: paths.clone(),
        machine,
        license,
        clock_state: state,
        index,
    })
}

/// Verified pre-migration safety copy of the encrypted database file (refuses the migration if it fails).
fn conn_checkpoint_copy(db_path: &Path, now: &str) -> Result<()> {
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect();
    let dest = db_path.with_extension(format!("premigrate-{stamp}"));
    std::fs::copy(db_path, &dest)?;
    let (a, b) = (std::fs::metadata(db_path)?.len(), std::fs::metadata(&dest)?.len());
    if a != b {
        return Err(CoreError::Invalid("pre-migration backup verification failed".into()));
    }
    Ok(())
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
    migrations::run(&mut conn, &|| Ok(()))?;
    let secret = load_chain_secret(&conn, &master)?;
    let env = Env {
        chain_key: ChainKey::derive(&secret),
        counter_id: 1,
        counter_code: "C1".into(),
    };
    let tx = conn.transaction()?;
    tx.execute("UPDATE counters SET machine_id = ?1 WHERE id = 1", params![machine.to_string()])?;
    tx.execute(
        "UPDATE license_state SET machine_id = ?1, license_key_b64 = ?2, plan_tier = ?3, max_counters = ?4, expiry_date = ?5, lock_state = 'NONE' WHERE id = 1",
        params![machine.to_string(), new_license_key.trim(), info.payload.plan, info.payload.max_counters, info.payload.expiry_date],
    )?;
    audit::log(&tx, &env, "REHOST", None, "C1", &format!("moved to {machine}"), &now)?;
    tx.commit()?;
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

    pub fn status(&self) -> AppStatus {
        AppStatus {
            initialized: true,
            machine_id: self.machine.to_string(),
            plan: self.license.payload.plan.clone(),
            license_state: state_text(self.license.state).into(),
            license_days_left: self.license.days_left,
            clock_state: self.clock_state.as_str().into(),
            posting_allowed: self.ensure_posting_allowed().is_ok(),
        }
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

    /// Renewal key entry after the grace period (or early renewal).
    pub fn apply_renewal(&mut self, key: &str, pk: &VerifyingKey, clock: &dyn Clock) -> Result<()> {
        let now = clock.now_utc();
        let info = license::verify_license(pk, key, &self.machine, date_part(&now))?;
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
        tx.commit()?;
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
        let tx = self.conn.transaction()?;
        auth::approve_with_owner_pin(&tx, &self.env, owner_id, owner_pin, "CLOCK_UNLOCK", "", &now)?;
        recovery::consume_token(&tx, pk, token, Purpose::ClockUnlock, &self.machine, &now)?;
        clock::apply_unlock(&tx, &now)?;
        audit::log(&tx, &self.env, "CLOCK_UNLOCKED", Some(owner_id), "", "vendor token accepted", &now)?;
        tx.commit()?;
        self.clock_state = ClockState::Ok;
        Ok(())
    }

    pub fn challenge(&self, purpose: Purpose, clock: &dyn Clock) -> Result<String> {
        recovery::create_challenge(&self.conn, purpose, &clock.now_utc())
    }
}
