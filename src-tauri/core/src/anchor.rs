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
    let file = AnchorFile {
        data: data.clone(),
        mac: mac_for(data)?,
    };
    let tmp = dir.join("anchor.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&file)?)?;
    std::fs::rename(&tmp, path(dir))?;
    Ok(())
}

/// `Ok(None)` when no anchor exists yet; `Err(Crypto)` when the file was edited.
pub fn read(dir: &Path) -> Result<Option<AnchorData>> {
    let p = path(dir);
    if !p.exists() {
        return Ok(None);
    }
    let file: AnchorFile = serde_json::from_slice(&std::fs::read(&p)?)?;
    if mac_for(&file.data)? != file.mac {
        return Err(CoreError::Crypto("anchor file was modified".into()));
    }
    Ok(Some(file.data))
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
