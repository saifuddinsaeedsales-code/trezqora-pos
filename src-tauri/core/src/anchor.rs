//! Anchors kept OUTSIDE the database (Blueprint 1.6) plus chain-head anchors recorded inside it (1.4).
//! The external file stops two cheap attacks: restoring an old DB copy to rewind the clock guard, and deleting
//! the DB to restart the 7-day trial. It is an integrity marker (HMAC), not a secret: a local administrator
//! who studies the app can still defeat it, which is why this is deterrence, not DRM.
use crate::audit::Env;
use crate::chain::{specs, ChainKey};
use crate::crypto::hkdf32;
use crate::ids::next_id;
use crate::license::LicenseError;
use crate::util::{hex_encode, parse_ts};
use crate::{CoreError, Result};
use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AnchorData {
    pub highest_tx_timestamp: String,
    pub trial_started: Option<String>,
    pub counter: i64,
    /// R2-A: highest licence `issued_at` ever applied on this PC. Absent (and not serialised) for older anchors, so
    /// their integrity marker stays valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highest_issued_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct AnchorFile {
    data: AnchorData,
    mac: String,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("anchor.json")
}

fn mac_for(data: &AnchorData) -> Result<String> {
    let key = hkdf32(b"TREZQORA anchor integrity marker", None, b"TREZQORA_ANCHOR_V1");
    let mut m = Hmac::<Sha256>::new_from_slice(&key).map_err(|_| CoreError::Crypto("bad anchor key".into()))?;
    m.update(serde_json::to_string(data)?.as_bytes());
    Ok(hex_encode(&m.finalize().into_bytes()))
}

pub fn write(dir: &Path, data: &AnchorData) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    // EA-05: flushed to disk before it replaces the old anchor.
    crate::util::write_durable(&path(dir), &dir.join("anchor.json.tmp"), seal_record(data)?.as_bytes())
}

/// `Ok(None)` when no anchor exists yet; `Err(Crypto)` when the file was edited or damaged.
pub fn read(dir: &Path) -> Result<Option<AnchorData>> {
    let p = path(dir);
    if !p.exists() {
        return Ok(None);
    }
    open_record(&std::fs::read(&p)?).map(Some)
}

// ---------------------------------------------------------------------------------------------------------------
// Anchor stores (audit fix 3b). The same HMAC-marked record is kept in the ProgramData file and, on Windows, in a
// registry mirror under HKEY_CURRENT_USER\Software\TREZQORA (the app runs without admin rights, so HKLM is not
// writable). The effective anchor is the later of the DB and every store. A user-writable file or registry value
// raises the bar against restoring an old database to rewind the clock guard; it is not tamper-proof against a
// local administrator who studies the app.

/// One place the anchor record is kept outside the database.
pub trait AnchorStore {
    fn name(&self) -> &'static str;
    /// `Ok(None)` when absent; `Err(Crypto)` when present but its integrity marker does not match.
    fn read(&self) -> Result<Option<AnchorData>>;
    fn write(&self, data: &AnchorData) -> Result<()>;
}

fn seal_record(data: &AnchorData) -> Result<String> {
    Ok(serde_json::to_string(&AnchorFile {
        data: data.clone(),
        mac: mac_for(data)?,
    })?)
}

fn open_record(raw: &[u8]) -> Result<AnchorData> {
    let file: AnchorFile = serde_json::from_slice(raw).map_err(|_| CoreError::Crypto("anchor record is damaged".into()))?;
    if !crate::crypto::ct_eq(mac_for(&file.data)?.as_bytes(), file.mac.as_bytes()) {
        return Err(CoreError::Crypto("anchor record was modified".into()));
    }
    Ok(file.data)
}

/// `anchor.json` in the anchor directory (`%PROGRAMDATA%\TREZQORA`).
pub struct FileAnchor(pub PathBuf);

impl AnchorStore for FileAnchor {
    fn name(&self) -> &'static str {
        "file"
    }
    fn read(&self) -> Result<Option<AnchorData>> {
        read(&self.0)
    }
    fn write(&self, data: &AnchorData) -> Result<()> {
        write(&self.0, data)
    }
}

/// Windows registry mirror: value `anchor` under `HKEY_CURRENT_USER\<subkey>`.
#[cfg(windows)]
pub struct RegistryAnchor {
    subkey: String,
}

#[cfg(windows)]
impl RegistryAnchor {
    pub const DEFAULT_SUBKEY: &'static str = "Software\\TREZQORA";
    pub fn new() -> Self {
        Self::at(Self::DEFAULT_SUBKEY)
    }
    pub fn at(subkey: &str) -> Self {
        RegistryAnchor {
            subkey: subkey.to_string(),
        }
    }
}

#[cfg(windows)]
impl Default for RegistryAnchor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl AnchorStore for RegistryAnchor {
    fn name(&self) -> &'static str {
        "registry"
    }
    fn read(&self) -> Result<Option<AnchorData>> {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey(&self.subkey) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        match key.get_value::<String, _>("anchor") {
            Ok(v) => open_record(v.as_bytes()).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn write(&self, data: &AnchorData) -> Result<()> {
        use winreg::enums::HKEY_CURRENT_USER;
        let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(&self.subkey)?;
        key.set_value("anchor", &seal_record(data)?)?;
        Ok(())
    }
}

/// In-memory mirror for tests (one per test thread), so tests never touch the real registry.
#[cfg(test)]
pub struct MemAnchor;

#[cfg(test)]
thread_local! {
    static MEM_ANCHOR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
impl MemAnchor {
    pub fn clear() {
        MEM_ANCHOR.with(|m| *m.borrow_mut() = None);
    }
    pub fn set_raw(raw: &str) {
        MEM_ANCHOR.with(|m| *m.borrow_mut() = Some(raw.to_string()));
    }
}

#[cfg(test)]
impl AnchorStore for MemAnchor {
    fn name(&self) -> &'static str {
        "registry"
    }
    fn read(&self) -> Result<Option<AnchorData>> {
        MEM_ANCHOR.with(|m| m.borrow().as_ref().map(|r| open_record(r.as_bytes())).transpose())
    }
    fn write(&self, data: &AnchorData) -> Result<()> {
        let raw = seal_record(data)?;
        MEM_ANCHOR.with(|m| *m.borrow_mut() = Some(raw));
        Ok(())
    }
}

/// The registry mirror for this build: the real registry on Windows, an in-memory fake in tests, none elsewhere.
pub fn mirror() -> Option<Box<dyn AnchorStore>> {
    #[cfg(test)]
    {
        Some(Box::new(MemAnchor))
    }
    #[cfg(all(windows, not(test)))]
    {
        Some(Box::new(RegistryAnchor::new()))
    }
    #[cfg(all(not(windows), not(test)))]
    {
        None
    }
}

/// Every store for this install: the anchor file plus the registry mirror where there is one.
pub fn stores(anchor_dir: &Path) -> Vec<Box<dyn AnchorStore>> {
    let mut v: Vec<Box<dyn AnchorStore>> = vec![Box::new(FileAnchor(anchor_dir.to_path_buf()))];
    if let Some(m) = mirror() {
        v.push(m);
    }
    v
}

/// What the stores hold together.
#[derive(Debug, Clone, Default)]
pub struct Combined {
    /// The latest value across the stores (highest timestamp, any trial marker, highest counter).
    pub data: Option<AnchorData>,
    /// Stores whose record failed its integrity check.
    pub tampered: Vec<&'static str>,
    /// Stores with no record.
    pub missing: Vec<&'static str>,
}

/// Reads every store and merges them: the later value always wins, so deleting or rolling back one store does
/// not rewind the guard while another still holds the later value.
pub fn read_all(stores: &[Box<dyn AnchorStore>]) -> Result<Combined> {
    let mut out = Combined::default();
    for s in stores {
        match s.read() {
            Ok(Some(d)) => {
                out.data = Some(match out.data.take() {
                    None => d,
                    Some(cur) => AnchorData {
                        highest_tx_timestamp: reconcile_highest(&cur.highest_tx_timestamp, Some(&d))?,
                        trial_started: cur.trial_started.or(d.trial_started),
                        counter: cur.counter.max(d.counter),
                        highest_issued_at: crate::entitlement::later(cur.highest_issued_at.as_deref(), d.highest_issued_at.as_deref()),
                    },
                });
            }
            Ok(None) => out.missing.push(s.name()),
            Err(CoreError::Crypto(_)) => out.tampered.push(s.name()),
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

pub fn write_all(stores: &[Box<dyn AnchorStore>], data: &AnchorData) -> Result<()> {
    for s in stores {
        s.write(data)?;
    }
    Ok(())
}

/// The later of the DB value and the external anchor value.
pub fn reconcile_highest(db_highest: &str, anchor: Option<&AnchorData>) -> Result<String> {
    Ok(match anchor {
        Some(a) if parse_ts(&a.highest_tx_timestamp)? > parse_ts(db_highest)? => a.highest_tx_timestamp.clone(),
        _ => db_highest.to_string(),
    })
}

/// A trial may only be started once per computer.
pub fn check_trial(anchor: Option<&AnchorData>, plan: &str) -> std::result::Result<(), LicenseError> {
    if plan == "TRIAL_7D" && anchor.is_some_and(|a| a.trial_started.is_some()) {
        return Err(LicenseError::TrialAlreadyUsed);
    }
    Ok(())
}

/// Records the head of every non-empty chain of this counter (used at shift close and every backup).
pub fn record_chain_anchors(conn: &Connection, env: &Env, reason: &str, now: &str) -> Result<usize> {
    let mut n = 0;
    for s in specs() {
        let head: Option<(i64, String)> = conn
            .query_row(
                &format!(
                    "SELECT chain_seq, row_hash FROM {} WHERE counter_id = ?1 AND chain_seq IS NOT NULL ORDER BY chain_seq DESC LIMIT 1",
                    s.table
                ),
                params![env.counter_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((seq, hash)) = head {
            let id = next_id(conn, "chain_anchors", env.counter_id)?;
            conn.execute(
                "INSERT INTO chain_anchors(id, counter_id, table_name, chain_seq, row_hash, anchored_for, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, env.counter_id, s.table, seq, hash, reason, now],
            )?;
            n += 1;
        }
    }
    Ok(n)
}

/// Short head fingerprint for slips and backup filenames (first 12 hex chars of the audit-chain head).
pub fn audit_head_short(conn: &Connection, env: &Env) -> Result<String> {
    let h: Option<String> = conn
        .query_row(
            "SELECT row_hash FROM audit_log WHERE counter_id = ?1 ORDER BY chain_seq DESC LIMIT 1",
            params![env.counter_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(h.map_or_else(|| "genesis".to_string(), |s| s.chars().take(12).collect()))
}

#[allow(dead_code)]
fn _key_type_check(_: &ChainKey) {}
