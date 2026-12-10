//! Shared posting guard (audit fix B1, Blueprint 1.6). Called by `db::posting` inside the posting's SAVEPOINT,
//! before its first write. It reads the stored state every time, so a long-running app cannot outlive its
//! licence or post with a clock set back:
//! - clock: `clock_state = LOCKED`, or `now` more than 24 h behind `highest_tx_timestamp` (never lowered), blocks;
//! - licence: the stored expiry is re-evaluated for `now`; past the 7-day grace blocks.
//!
//! A refusal is `PostingBlocked`; the caller's SAVEPOINT rolls back, so nothing is written.
use crate::audit::{self, Env};
use crate::clock::{ClockState, IGNORE_SECS, LOCK_SECS};
use crate::license::{state_for, LicenseState};
use crate::util::{date_part, diff_secs};
use crate::{CoreError, Result};
use rusqlite::{Connection, OptionalExtension};

pub fn check(conn: &Connection, now: &str) -> Result<()> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT highest_tx_timestamp, clock_state, expiry_date FROM license_state WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (highest, clock_state, expiry) =
        row.ok_or_else(|| CoreError::PostingBlocked("licence state is missing; postings are blocked".into()))?;
    if ClockState::parse(&clock_state) == ClockState::Locked {
        return Err(CoreError::PostingBlocked(
            "system clock was set back more than 24 hours; Owner PIN and a vendor unlock token are required".into(),
        ));
    }
    let behind = diff_secs(&highest, now)?;
    if behind > LOCK_SECS {
        return Err(CoreError::PostingBlocked(format!(
            "the system clock is more than 24 hours behind the last posting ({highest} UTC); correct the clock"
        )));
    }
    let (state, _) = state_for(&expiry, date_part(now))
        .map_err(|_| CoreError::PostingBlocked("licence expiry is unreadable; postings are blocked".into()))?;
    if state == LicenseState::Blocked {
        return Err(CoreError::PostingBlocked("license expired; enter a renewal key".into()));
    }
    Ok(())
}

/// The guard as `db::posting` runs it, inside the posting's SAVEPOINT: `check` (read-only, unchanged), then the
/// in-session clock warning (M2). When `now` is more than 10 minutes behind `highest_tx_timestamp` (and not over
/// 24 h, which `check` already refused) and the stored state is not yet WARNING, the state is persisted as WARNING
/// and ONE `CLOCK_WARNING` audit row is written, with the same text as the boot path. Later bills find the state
/// already WARNING and write nothing. It only ever moves OK -> WARNING; recovery stays with `clock::apply` (boot).
pub fn on_posting(conn: &Connection, env: &Env, now: &str) -> Result<()> {
    check(conn, now)?;
    let (highest, stored): (String, String) = conn.query_row(
        "SELECT highest_tx_timestamp, clock_state FROM license_state WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if ClockState::parse(&stored) == ClockState::Ok && diff_secs(&highest, now)? > IGNORE_SECS {
        conn.execute("UPDATE license_state SET clock_state = 'WARNING' WHERE id = 1", [])?;
        audit::log(conn, env, "CLOCK_WARNING", None, "", &format!("highest {highest} now {now}"), now)?;
    }
    Ok(())
}
