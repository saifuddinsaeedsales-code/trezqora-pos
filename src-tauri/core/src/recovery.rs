//! Vendor-signed recovery tokens: OWNER_PIN_RESET and CLOCK_UNLOCK (Blueprint 1.6).
//! The app shows `Machine ID + challenge nonce`; the vendor returns a signed, single-use token valid for 24 h.
use crate::crypto::random_bytes;
use crate::machine::MachineId;
use crate::signed;
use crate::util::{add_secs, diff_secs, hex_encode};
use crate::{CoreError, Result};
use ed25519_dalek::VerifyingKey;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const TOKEN_TTL_SECS: i64 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    OwnerPinReset,
    ClockUnlock,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::OwnerPinReset => "OWNER_PIN_RESET",
            Purpose::ClockUnlock => "CLOCK_UNLOCK",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TokenPayload {
    pub v: u8,
    pub purpose: String,
    pub machine_id: String,
    pub nonce: String,
    pub expires_at: String,
}

/// Creates a challenge nonce (valid 24 h) to show on the locked-out screen.
pub fn create_challenge(conn: &Connection, purpose: Purpose, now: &str) -> Result<String> {
    let nonce = hex_encode(&random_bytes::<16>());
    let expires = add_secs(now, TOKEN_TTL_SECS)?;
    let id = crate::ids::next_id(conn, "recovery_challenges", 1)?;
    conn.execute(
        "INSERT INTO recovery_challenges(id, purpose, nonce, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, purpose.as_str(), nonce, now, expires],
    )?;
    Ok(nonce)
}

/// Verifies a token and marks its challenge used. Call inside a transaction.
pub fn consume_token(conn: &Connection, pk: &VerifyingKey, token: &str, purpose: Purpose, local: &MachineId, now: &str) -> Result<()> {
    let bytes = signed::open(pk, token).map_err(|_| CoreError::Invalid("recovery token is not valid".into()))?;
    let p: TokenPayload = serde_json::from_slice(&bytes).map_err(|_| CoreError::Invalid("recovery token is malformed".into()))?;
    if p.v != 1 || p.purpose != purpose.as_str() {
        return Err(CoreError::Invalid("recovery token is for a different purpose".into()));
    }
    let bound = MachineId::parse(&p.machine_id).ok_or_else(|| CoreError::Invalid("recovery token is malformed".into()))?;
    if !bound.matches(local) {
        return Err(CoreError::Invalid("recovery token is for a different computer".into()));
    }
    if diff_secs(&p.expires_at, now)? <= 0 {
        return Err(CoreError::Invalid("recovery token has expired".into()));
    }
    let row: Option<(i64, String, Option<String>)> = conn
        .query_row(
            "SELECT id, expires_at, used_at FROM recovery_challenges WHERE nonce = ?1 AND purpose = ?2",
            params![p.nonce, purpose.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (id, expires_at, used_at) =
        row.ok_or_else(|| CoreError::Invalid("recovery token does not match a challenge from this computer".into()))?;
    if used_at.is_some() {
        return Err(CoreError::Invalid("recovery token was already used".into()));
    }
    if diff_secs(&expires_at, now)? <= 0 {
        return Err(CoreError::Invalid("recovery challenge has expired".into()));
    }
    conn.execute("UPDATE recovery_challenges SET used_at = ?1 WHERE id = ?2", params![now, id])?;
    Ok(())
}
