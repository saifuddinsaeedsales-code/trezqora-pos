//! Minimal shift opening for Stage 4 (Blueprint 4 TS01/TF01). A sale or customer return must belong to the
//! cashier's open shift on this counter (schema guards `guard_inv_shift` / `guard_cret_shift`). Blind closing,
//! expected totals and the chained close are Stage 5 (TF01-A01).
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::ids::next_id;
use crate::money;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Shift {
    pub id: i64,
    pub cashier_id: i64,
    pub opened_at: String,
    pub opening_float_paisa: i64,
}

/// The user's open shift on this counter, if any.
pub fn current(conn: &Connection, counter_id: i64, user_id: i64) -> Result<Option<Shift>> {
    Ok(conn
        .query_row(
            "SELECT id, cashier_id, opened_at, opening_float_paisa FROM shifts
             WHERE counter_id = ?1 AND cashier_id = ?2 AND status = 'OPEN' ORDER BY id DESC LIMIT 1",
            params![counter_id, user_id],
            |r| {
                Ok(Shift {
                    id: r.get(0)?,
                    cashier_id: r.get(1)?,
                    opened_at: r.get(2)?,
                    opening_float_paisa: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn require_open(conn: &Connection, counter_id: i64, user_id: i64) -> Result<Shift> {
    current(conn, counter_id, user_id)?.ok_or_else(|| CoreError::Invalid("open your shift first (opening float)".into()))
}

/// Opens a shift with the cash float in the drawer. One open shift per user per counter.
pub fn open(ctx: &CoreContext, u: &AuthUser, opening_float_paisa: i64, now: &str) -> Result<Shift> {
    if !(u.is_owner() || u.permissions.pos_sale || u.permissions.pos_return) {
        return Err(CoreError::Forbidden("needs the pos_sale permission".into()));
    }
    ctx.ensure_posting_allowed()?;
    if !(0..=money::MAX_PAISA).contains(&opening_float_paisa) {
        return Err(CoreError::Invalid("opening float must be 0 or more".into()));
    }
    let conn = &ctx.conn;
    crate::db::atomic(
        conn,
        |_| false,
        || {
            if current(conn, ctx.env.counter_id, u.id)?.is_some() {
                return Err(CoreError::Invalid("your shift is already open".into()));
            }
            let id = next_id(conn, "shifts", ctx.env.counter_id)?;
            conn.execute(
            "INSERT INTO shifts(id, counter_id, cashier_id, opened_at, status, opening_float_paisa) VALUES (?1, ?2, ?3, ?4, 'OPEN', ?5)",
            params![id, ctx.env.counter_id, u.id, now, opening_float_paisa],
        )?;
            audit::log(
                conn,
                &ctx.env,
                "SHIFT_OPENED",
                Some(u.id),
                &format!("SHIFT-{id}"),
                &format!("float {opening_float_paisa}"),
                now,
            )?;
            require_open(conn, ctx.env.counter_id, u.id)
        },
    )
}
