//! Anti-clock-tamper guard (Blueprint 1.6). Compares now with the highest business timestamp ever seen.
//! Backward jump <= 10 min: ignored. 10 min..24 h: WARNING (selling continues). > 24 h: LOCKED (read-only).
//! `highest_tx_timestamp` is never lowered.
use crate::util::{diff_secs, parse_ts};
use crate::{CoreError, Result};
use rusqlite::{params, Connection};

pub const IGNORE_SECS: i64 = 10 * 60;
pub const LOCK_SECS: i64 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockState {
    Ok,
    Warning,
    Locked,
}

impl ClockState {
    pub fn as_str(self) -> &'static str {
        match self {
            ClockState::Ok => "OK",
            ClockState::Warning => "WARNING",
            ClockState::Locked => "LOCKED",
        }
    }
    pub fn parse(s: &str) -> ClockState {
        match s {
            "WARNING" => ClockState::Warning,
            "LOCKED" => ClockState::Locked,
            _ => ClockState::Ok,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClockCheck {
    pub previous: ClockState,
    pub state: ClockState,
    pub highest_tx: String,
}

impl ClockCheck {
    pub fn changed(&self) -> bool {
        self.previous != self.state
    }
}

/// Pure decision function (unit-tested for every tolerance band).
pub fn evaluate(now: &str, highest_tx: &str, previous: ClockState) -> Result<ClockCheck> {
    let back = diff_secs(highest_tx, now)?; // > 0 when the clock is behind the highest timestamp
    let highest = if back < 0 { now.to_string() } else { highest_tx.to_string() };
    let state = if previous == ClockState::Locked || back > LOCK_SECS {
        ClockState::Locked
    } else if back > IGNORE_SECS {
        ClockState::Warning
    } else if back <= 0 {
        ClockState::Ok
    } else {
        previous
    };
    Ok(ClockCheck {
        previous,
        state,
        highest_tx: highest,
    })
}

/// Loads the license_state row, applies the guard (using the higher of DB and external anchor) and saves the result.
pub fn apply(conn: &Connection, now: &str, anchor_highest: Option<&str>) -> Result<ClockCheck> {
    let (db_highest, prev, lock_state): (String, String, String) = conn.query_row(
        "SELECT highest_tx_timestamp, clock_state, lock_state FROM license_state WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let effective = match anchor_highest {
        Some(a) if parse_ts(a)? > parse_ts(&db_highest)? => a.to_string(),
        _ => db_highest,
    };
    let check = evaluate(now, &effective, ClockState::parse(&prev))?;
    let new_lock = match (check.state, lock_state.as_str()) {
        (ClockState::Locked, "HARDWARE_MISMATCH") => "HARDWARE_MISMATCH",
        (ClockState::Locked, _) => "CLOCK_TAMPER",
        (_, "CLOCK_TAMPER") => "NONE",
        (_, other) => other,
    };
    conn.execute(
        "UPDATE license_state SET highest_tx_timestamp = ?1, last_verified_timestamp = ?2, clock_state = ?3, lock_state = ?4 WHERE id = 1",
        params![check.highest_tx, now, check.state.as_str(), new_lock],
    )?;
    Ok(check)
}

/// Raises the highest business timestamp (call when a transaction posts). Never lowers it.
pub fn record_tx(conn: &Connection, ts: &str) -> Result<()> {
    conn.execute(
        "UPDATE license_state SET highest_tx_timestamp = ?1 WHERE id = 1 AND highest_tx_timestamp < ?1",
        params![ts],
    )?;
    Ok(())
}

/// Applies a verified CLOCK_UNLOCK: clears the lock and re-bases the highest timestamp on the corrected clock.
pub fn apply_unlock(conn: &Connection, now: &str) -> Result<()> {
    conn.execute(
        "UPDATE license_state SET clock_state = 'OK', lock_state = CASE WHEN lock_state = 'CLOCK_TAMPER' THEN 'NONE' ELSE lock_state END,
         highest_tx_timestamp = ?1, last_verified_timestamp = ?1 WHERE id = 1",
        params![now],
    )?;
    Ok(())
}

pub fn ensure_posting_allowed(state: ClockState) -> Result<()> {
    if state == ClockState::Locked {
        return Err(CoreError::PostingBlocked(
            "system clock was set back more than 24 hours; Owner PIN and a vendor unlock token are required".into(),
        ));
    }
    Ok(())
}
