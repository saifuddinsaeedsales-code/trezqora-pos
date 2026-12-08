//! CP-30: crash-safe open bill. The open bill is saved after every change as a draft owned by the core (SQLCipher,
//! `synchronous = FULL`), one per counter PC and user. A draft is never a posting: it changes no stock, document
//! number, ledger, Customer Credit, cash total, report or FBR queue row, and it carries no payment and no approval.
//! On resume every line is quoted again (price, stock, batch expiry, FEFO, tax, discount rules) and each difference
//! from the last save is listed for the cashier before payment. Posting the sale or holding the bill deletes the
//! draft in the same transaction (`clear_in_tx`), so a posted bill can never be resumed. A corrupt draft is reported
//! as `CORRUPT`, never shown, and can be discarded or overwritten; it never blocks billing.
use crate::app::CoreContext;
use crate::auth::AuthUser;
use crate::pos::{self, SaleInput, SaleLineInput};
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const MAX_LINES: usize = 200;
const MAX_CART_JSON: usize = 200_000;

/// What the bill screen saves. No payments, no Owner PIN, no patient details.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DraftInput {
    #[serde(default)]
    pub customer_id: Option<i64>,
    pub lines: Vec<SaleLineInput>,
    /// The bill table as the screen shows it (labels, keys); opaque to the core, validated as JSON.
    #[serde(default)]
    pub cart_json: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    /// Per line: (medicine id, line total) when the line could be priced at save time.
    lines: Vec<(i64, Option<i64>)>,
    grand_total_paisa: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DraftStatus {
    /// NONE, OK or CORRUPT. A CORRUPT draft is never shown, only discarded or overwritten.
    pub status: String,
    pub updated_at: String,
    pub lines: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Resumed {
    pub draft: DraftInput,
    /// Every difference from the last save, one sentence each. Empty = nothing changed.
    pub changes: Vec<String>,
    pub old_total_paisa: Option<i64>,
    /// None when the bill cannot be priced as it stands (see `changes`).
    pub new_total_paisa: Option<i64>,
}

fn require_pos(u: &AuthUser) -> Result<()> {
    if u.is_owner() || u.permissions.pos_sale {
        Ok(())
    } else {
        Err(CoreError::Forbidden("needs the pos_sale permission".into()))
    }
}

fn as_sale(d: &DraftInput) -> SaleInput {
    SaleInput {
        customer_id: d.customer_id,
        lines: d.lines.clone(),
        ..Default::default()
    }
}

fn snapshot(ctx: &CoreContext, u: &AuthUser, d: &DraftInput, now: &str) -> Snapshot {
    match pos::quote(ctx, u, &as_sale(d), now) {
        Ok(q) => Snapshot {
            lines: d
                .lines
                .iter()
                .enumerate()
                .map(|(i, l)| (l.medicine_id, q.lines.get(i).map(|x| x.line_total_paisa)))
                .collect(),
            grand_total_paisa: Some(q.grand_total_paisa),
        },
        Err(_) => Snapshot {
            lines: d.lines.iter().map(|l| (l.medicine_id, None)).collect(),
            grand_total_paisa: None,
        },
    }
}

/// Saves (or, for an empty bill, deletes) the user's draft on this counter. Not a posting.
pub fn save(ctx: &CoreContext, u: &AuthUser, d: &DraftInput, now: &str) -> Result<()> {
    require_pos(u)?;
    if d.lines.is_empty() {
        return discard(ctx, u);
    }
    if d.lines.len() > MAX_LINES || d.cart_json.len() > MAX_CART_JSON {
        return Err(CoreError::Invalid("the bill is too large to save".into()));
    }
    if !d.cart_json.is_empty() && serde_json::from_str::<serde_json::Value>(&d.cart_json).is_err() {
        return Err(CoreError::Invalid("bill data is not valid".into()));
    }
    let draft = serde_json::to_string(d)?;
    let snap = serde_json::to_string(&snapshot(ctx, u, d, now))?;
    ctx.conn.execute(
        "INSERT INTO pos_drafts(counter_id, user_id, draft_json, snapshot_json, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(counter_id, user_id) DO UPDATE SET draft_json = excluded.draft_json, snapshot_json = excluded.snapshot_json,
         updated_at = excluded.updated_at",
        params![ctx.env.counter_id, u.id, draft, snap, now],
    )?;
    Ok(())
}

fn load(ctx: &CoreContext, u: &AuthUser) -> Result<Option<(String, String, String)>> {
    Ok(ctx
        .conn
        .query_row(
            "SELECT draft_json, snapshot_json, updated_at FROM pos_drafts WHERE counter_id = ?1 AND user_id = ?2",
            params![ctx.env.counter_id, u.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// Whether this user has a draft on this counter. Another user's draft is never visible.
pub fn status(ctx: &CoreContext, u: &AuthUser) -> Result<DraftStatus> {
    require_pos(u)?;
    Ok(match load(ctx, u) {
        Ok(None) => DraftStatus {
            status: "NONE".into(),
            updated_at: String::new(),
            lines: 0,
        },
        Ok(Some((json, _, at))) => match serde_json::from_str::<DraftInput>(&json) {
            Ok(d) if !d.lines.is_empty() => DraftStatus {
                status: "OK".into(),
                updated_at: at,
                lines: d.lines.len(),
            },
            _ => DraftStatus {
                status: "CORRUPT".into(),
                updated_at: at,
                lines: 0,
            },
        },
        // An unreadable row (e.g. wrong type) is reported, never an error that blocks the screen.
        Err(_) => DraftStatus {
            status: "CORRUPT".into(),
            updated_at: String::new(),
            lines: 0,
        },
    })
}

fn strip_line_prefix(e: &str) -> &str {
    match e.strip_prefix("Line 1: ") {
        Some(rest) => rest,
        None => e,
    }
}

/// Re-checks the draft against today's prices, stock, expiry, FEFO, tax and discount rules and lists every change.
/// Nothing is posted and the draft stays until the sale is posted, held or discarded.
pub fn resume(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Resumed> {
    require_pos(u)?;
    let (json, snap_json, _) = load(ctx, u)?.ok_or_else(|| CoreError::Invalid("there is no saved bill".into()))?;
    let draft: DraftInput = serde_json::from_str(&json)
        .ok()
        .filter(|d: &DraftInput| !d.lines.is_empty())
        .ok_or_else(|| CoreError::Invalid("the saved bill cannot be read; discard it and start a new bill".into()))?;
    let snap: Snapshot = serde_json::from_str(&snap_json).unwrap_or_default();
    let mut changes = Vec::new();
    let mut per_line: Vec<Option<i64>> = Vec::new();
    for (i, l) in draft.lines.iter().enumerate() {
        let one = SaleInput {
            customer_id: draft.customer_id,
            lines: vec![l.clone()],
            ..Default::default()
        };
        match pos::quote(ctx, u, &one, now) {
            Ok(q) => {
                let ql = &q.lines[0];
                per_line.push(Some(ql.line_total_paisa));
                let old = snap.lines.get(i).filter(|(m, _)| *m == l.medicine_id).and_then(|(_, t)| *t);
                if let Some(old) = old {
                    if old != ql.line_total_paisa {
                        changes.push(format!(
                            "Line {} {}: amount was {}, now {}",
                            i + 1,
                            ql.label,
                            crate::money::format_paisa(old),
                            crate::money::format_paisa(ql.line_total_paisa)
                        ));
                    }
                }
            }
            Err(e) => {
                per_line.push(None);
                changes.push(format!("Line {}: {}", i + 1, strip_line_prefix(&e.to_string())));
            }
        }
    }
    let new_total = pos::quote(ctx, u, &as_sale(&draft), now).ok().map(|q| q.grand_total_paisa);
    if let (Some(a), Some(b)) = (snap.grand_total_paisa, new_total) {
        if a != b {
            changes.push(format!(
                "Bill total was {}, now {}",
                crate::money::format_paisa(a),
                crate::money::format_paisa(b)
            ));
        }
    }
    if new_total.is_none() && per_line.iter().all(Option::is_some) {
        changes.push("The bill cannot be priced as it stands; check the lines before payment".into());
    }
    Ok(Resumed {
        draft,
        changes,
        old_total_paisa: snap.grand_total_paisa,
        new_total_paisa: new_total,
    })
}

/// Deletes this user's draft on this counter (the screen asks for confirmation first).
pub fn discard(ctx: &CoreContext, u: &AuthUser) -> Result<()> {
    require_pos(u)?;
    clear_in_tx(&ctx.conn, ctx.env.counter_id, u.id)
}

/// Called inside the posting transaction of a sale or a held bill.
pub(crate) fn clear_in_tx(conn: &Connection, counter_id: i64, user_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM pos_drafts WHERE counter_id = ?1 AND user_id = ?2",
        params![counter_id, user_id],
    )?;
    Ok(())
}
