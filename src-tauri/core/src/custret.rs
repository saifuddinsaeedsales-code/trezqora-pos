//! TS01-A02 Customer Return (`RET-INV`, Blueprint 4, 1.3). Found by invoice number or a signed receipt QR; needs
//! the Owner PIN unless the cashier holds `pos_return`. Partial or full; `sales_items.returned_ea` hard-locks a
//! double return (Rust check plus the schema CHECK `returned_ea <= sold_ea`). Line refund =
//! `line_total * returned / sold` half up; the return that completes a line takes the remainder so a line never
//! refunds more than its total. The invoice `rounding_diff` is refunded only when the invoice becomes fully
//! returned. Stock goes back to the sold batch (`CUSTOMER_RETURN_IN`); refunds belong to the open shift.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{approve_with_owner_pin, first_owner_id, AuthUser};
use crate::chain::{items_digest_for, items_digest_from_lines, next_link, row_hash, spec_for, FieldVal};
use crate::ids::{next_doc_number, next_id};
use crate::ledger::{self, PartyEntry};
use crate::money::{self, div_half_up};
use crate::receipt;
use crate::shift;
use crate::stock::{append_movement, append_narcotics, is_controlled, MovementInput, NarcoticsEntry};
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const REFUND_MODES: [&str; 3] = ["CASH", "BANK_ONLINE", "CREDIT_ADJUST"];

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceItem {
    pub sales_item_id: i64,
    pub medicine_id: i64,
    pub label: String,
    pub sold_ea: i64,
    pub returned_ea: i64,
    pub line_total_paisa: i64,
    pub refunded_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceView {
    pub invoice_id: i64,
    pub invoice_number: String,
    pub created_at: String,
    pub customer_id: Option<i64>,
    pub customer_name: String,
    pub payment_mode: String,
    pub grand_total_paisa: i64,
    pub rounding_diff_paisa: i64,
    /// Who billed it (F1: a non-Owner's CASH refund on their own bill needs the Owner PIN; the screen asks for it).
    pub cashier_id: i64,
    pub items: Vec<InvoiceItem>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReturnLine {
    pub sales_item_id: i64,
    pub returned_ea: i64,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomerReturnInput {
    /// Invoice number (`INV-000123`) or the scanned receipt QR.
    pub invoice_ref: String,
    pub lines: Vec<ReturnLine>,
    pub refund_mode: String,
    /// Needed unless the user is a cashier holding `pos_return`.
    #[serde(default)]
    pub owner_pin: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomerReturnResult {
    pub return_id: i64,
    pub return_number: String,
    pub invoice_number: String,
    pub refund_amount_paisa: i64,
    pub refund_mode: String,
    pub full_return: bool,
}

fn can_start(u: &AuthUser) -> Result<()> {
    if u.is_owner() || u.permissions.pos_sale || u.permissions.pos_return {
        Ok(())
    } else {
        Err(CoreError::Forbidden("needs the pos_sale or pos_return permission".into()))
    }
}

fn resolve_number(ctx: &CoreContext, r: &str) -> Result<String> {
    let t = r.trim();
    if t.starts_with("TZQ1|") {
        receipt::verify_qr(&ctx.env.chain_key, t)
    } else {
        Ok(t.to_ascii_uppercase())
    }
}

fn load(conn: &Connection, number: &str) -> Result<InvoiceView> {
    let head = conn
        .query_row(
            "SELECT i.id, i.invoice_number, i.created_at, i.customer_id, COALESCE(c.name, ''), i.payment_mode, i.grand_total_paisa,
                i.rounding_diff_paisa, i.cashier_id
             FROM sales_invoices i LEFT JOIN customers c ON c.id = i.customer_id WHERE i.invoice_number = ?1",
            params![number],
            |r| {
                Ok(InvoiceView {
                    invoice_id: r.get(0)?,
                    invoice_number: r.get(1)?,
                    created_at: r.get(2)?,
                    customer_id: r.get(3)?,
                    customer_name: r.get(4)?,
                    payment_mode: r.get(5)?,
                    grand_total_paisa: r.get(6)?,
                    rounding_diff_paisa: r.get(7)?,
                    cashier_id: r.get(8)?,
                    items: Vec::new(),
                })
            },
        )
        .optional()?;
    let mut v = head.ok_or_else(|| CoreError::Invalid(format!("invoice {number} not found")))?;
    let mut st = conn.prepare(
        "SELECT s.id, s.medicine_id, m.brand_name || ' ' || m.strength, s.sold_ea, s.returned_ea, s.line_total_paisa,
            (SELECT COALESCE(SUM(refund_line_total_paisa), 0) FROM customer_return_items WHERE sales_item_id = s.id)
         FROM sales_items s JOIN medicines m ON m.id = s.medicine_id WHERE s.invoice_id = ?1 ORDER BY s.id",
    )?;
    let rows = st.query_map(params![v.invoice_id], |r| {
        Ok(InvoiceItem {
            sales_item_id: r.get(0)?,
            medicine_id: r.get(1)?,
            label: r.get::<_, String>(2)?.trim().to_string(),
            sold_ea: r.get(3)?,
            returned_ea: r.get(4)?,
            line_total_paisa: r.get(5)?,
            refunded_paisa: r.get(6)?,
        })
    })?;
    v.items = rows.collect::<std::result::Result<_, _>>()?;
    Ok(v)
}

/// Finds an invoice for a return (by number or receipt QR). Batches and costs are not shown.
pub fn lookup(ctx: &CoreContext, u: &AuthUser, invoice_ref: &str) -> Result<InvoiceView> {
    can_start(u)?;
    load(&ctx.conn, &resolve_number(ctx, invoice_ref)?)
}

/// Refund for returning `n` of a line: proportional half up; the return that completes the line takes the
/// remainder; never more than what is left of the line.
pub fn line_refund(line_total: i64, sold: i64, already_returned: i64, already_refunded: i64, n: i64) -> Result<i64> {
    if n <= 0 || already_returned + n > sold {
        return Err(CoreError::Invalid("return quantity is more than what is left on this line".into()));
    }
    let left = line_total - already_refunded;
    if already_returned + n == sold {
        return Ok(left.max(0));
    }
    let r = div_half_up(i128::from(line_total) * i128::from(n), i128::from(sold), "refund")?;
    Ok(r.min(left).max(0))
}

/// Refund channel rules (audit fix 3d; DECISIONS.md, PROPOSED parts marked there):
/// - A credit invoice (payment mode CREDIT) is never refunded in cash or by bank: the return is reversed against
///   the customer's Credit Account (CREDIT_ADJUST), also when the customer has since paid it off (PROPOSED).
/// - Mixed/split invoices: CASH out is capped at the CASH leg minus earlier CASH refunds of this invoice.
/// - Money out by any channel (CASH + BANK_ONLINE) is capped at the money actually received (CASH + CARD +
///   BANK_ONLINE legs) minus earlier CASH/BANK_ONLINE refunds, so the credit part never leaves as money (PROPOSED).
fn check_refund_channel(conn: &Connection, inv: &InvoiceView, mode: &str, refund: i64) -> Result<()> {
    if inv.payment_mode == "CREDIT" && mode != "CREDIT_ADJUST" {
        return Err(CoreError::Invalid(
            "this invoice was sold on Customer Credit: the return goes back to the Credit Account (CREDIT_ADJUST), not cash or bank".into(),
        ));
    }
    let leg = |channels: &str| -> Result<i64> {
        Ok(conn.query_row(
            &format!("SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = ?1 AND channel IN ({channels})"),
            params![inv.invoice_id],
            |r| r.get(0),
        )?)
    };
    let refunded = |m: &str| -> Result<i64> {
        Ok(conn.query_row(
            "SELECT COALESCE(SUM(refund_amount_paisa), 0) FROM customer_returns WHERE original_invoice_id = ?1 AND refund_mode = ?2",
            params![inv.invoice_id, m],
            |r| r.get(0),
        )?)
    };
    let money_left = leg("'CASH', 'CARD', 'BANK_ONLINE'")? - refunded("CASH")? - refunded("BANK_ONLINE")?;
    let cap = match mode {
        "CASH" => (leg("'CASH'")? - refunded("CASH")?).min(money_left),
        "BANK_ONLINE" => money_left,
        _ => return Ok(()),
    };
    if refund > cap {
        return Err(CoreError::Invalid(format!(
            "{mode} refund of {} is more than the {} received that way and not yet refunded",
            money::format_paisa(refund),
            money::format_paisa(cap.max(0))
        )));
    }
    Ok(())
}

pub fn post(ctx: &CoreContext, u: &AuthUser, input: &CustomerReturnInput, now: &str) -> Result<CustomerReturnResult> {
    can_start(u)?;
    ctx.ensure_module(crate::entitlement::Module::Pos)?;
    ctx.ensure_posting_allowed()?;
    let conn = &ctx.conn;
    let mode = input.refund_mode.trim().to_ascii_uppercase();
    if !REFUND_MODES.contains(&mode.as_str()) {
        return Err(CoreError::Invalid("refund by CASH, BANK_ONLINE or CREDIT_ADJUST".into()));
    }
    let number = resolve_number(ctx, &input.invoice_ref)?;
    let inv = load(conn, &number)?;
    let open_shift = shift::require_open(conn, ctx.env.counter_id, u.id)?;
    // The 24 h clock refusal keeps priority over the M2 opened_at refusal.
    crate::guard::check(conn, now)?;
    shift::ensure_not_before_open(&open_shift, now)?;
    // Approval: a cashier with pos_return approves their own return; everyone else needs the Owner PIN, checked
    // in its own step so failed attempts and the lockout survive a later rollback. F1 (Owner decision 11 Dec 2026):
    // a CASH refund on an invoice the same non-Owner billed always needs the Owner PIN, even with pos_return.
    let own_cash = !u.is_owner() && mode == "CASH" && inv.cashier_id == u.id;
    let approved_by = if !u.is_owner() && u.permissions.pos_return && !own_cash {
        u.id
    } else {
        if input.owner_pin.is_empty() {
            return Err(CoreError::Invalid(if own_cash {
                "Owner PIN is required: a cash refund on your own bill needs the Owner".into()
            } else {
                "Owner PIN is required for this return".into()
            }));
        }
        let owner = if u.is_owner() {
            u.id
        } else {
            first_owner_id(conn)?.ok_or_else(|| CoreError::Invalid("no active Owner".into()))?
        };
        // Fail fast before the PIN step; db::posting re-checks inside the transaction.
        crate::guard::check(conn, now)?;
        let action = if own_cash { "CUSTOMER_RETURN_OWN_CASH" } else { "CUSTOMER_RETURN" };
        approve_with_owner_pin(conn, &ctx.env, owner, &input.owner_pin, action, &inv.invoice_number, now)?;
        owner
    };
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || post_inner(ctx, u, &inv, input, &mode, approved_by, now),
    )
}

fn post_inner(
    ctx: &CoreContext,
    u: &AuthUser,
    inv: &InvoiceView,
    input: &CustomerReturnInput,
    mode: &str,
    approved_by: i64,
    now: &str,
) -> Result<CustomerReturnResult> {
    let conn = &ctx.conn;
    let env = &ctx.env;
    let shift = shift::require_open(conn, env.counter_id, u.id)?;
    shift::ensure_not_before_open(&shift, now)?;
    if input.lines.is_empty() {
        return Err(CoreError::Invalid("choose at least one item to return".into()));
    }
    let mut seen = BTreeSet::new();
    // (sales_item, n, refund, batch_id)
    let mut plan: Vec<(&InvoiceItem, i64, i64, i64)> = Vec::new();
    for l in &input.lines {
        if !seen.insert(l.sales_item_id) {
            return Err(CoreError::Invalid("an item is listed twice".into()));
        }
        let it = inv
            .items
            .iter()
            .find(|i| i.sales_item_id == l.sales_item_id)
            .ok_or_else(|| CoreError::Invalid("item is not on this invoice".into()))?;
        if l.returned_ea <= 0 {
            return Err(CoreError::Invalid(format!("{}: return quantity must be at least 1", it.label)));
        }
        if it.returned_ea + l.returned_ea > it.sold_ea {
            return Err(CoreError::Invalid(format!(
                "{}: only {} EA left to return (already returned {})",
                it.label,
                it.sold_ea - it.returned_ea,
                it.returned_ea
            )));
        }
        let refund = line_refund(it.line_total_paisa, it.sold_ea, it.returned_ea, it.refunded_paisa, l.returned_ea)?;
        let batch: i64 = conn.query_row("SELECT batch_id FROM sales_items WHERE id = ?1", params![it.sales_item_id], |r| {
            r.get(0)
        })?;
        plan.push((it, l.returned_ea, refund, batch));
    }
    let full = inv.items.iter().all(|it| {
        let now_ret = plan.iter().find(|p| p.0.sales_item_id == it.sales_item_id).map_or(0, |p| p.1);
        it.returned_ea + now_ret == it.sold_ea
    });
    let lines_total = plan.iter().try_fold(0i64, |a, p| money::add(a, p.2, "refund"))?;
    let refund_total = if full {
        (lines_total + inv.rounding_diff_paisa).max(0)
    } else {
        lines_total
    };
    if mode == "CREDIT_ADJUST" && inv.customer_id.is_none() {
        return Err(CoreError::Invalid(
            "CREDIT_ADJUST needs an invoice with a Customer Credit customer".into(),
        ));
    }
    check_refund_channel(conn, inv, mode, refund_total)?;

    let return_number = next_doc_number(conn, env.counter_id, &env.counter_code, "RET-INV")?;
    let return_id = next_id(conn, "customer_returns", env.counter_id)?;
    let first = next_id(conn, "customer_return_items", env.counter_id)?;
    let ids: Vec<i64> = (0..plan.len() as i64).map(|k| first + k).collect();
    let digest_lines: Vec<Vec<FieldVal>> = plan
        .iter()
        .zip(&ids)
        .map(|((it, n, refund, batch), id)| {
            vec![
                FieldVal::Int(*id),
                FieldVal::Int(return_id),
                FieldVal::Int(it.sales_item_id),
                FieldVal::Int(*batch),
                FieldVal::Int(*n),
                FieldVal::Int(*refund),
            ]
        })
        .collect();
    let items_digest = items_digest_from_lines(&digest_lines);
    let link = next_link(conn, &env.chain_key, "customer_returns", env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(&return_number),
        FieldVal::Int(inv.invoice_id),
        FieldVal::Int(shift.id),
        FieldVal::text(mode),
        FieldVal::Int(refund_total),
        FieldVal::Int(u.id),
        FieldVal::Int(approved_by),
        FieldVal::text(&items_digest),
        FieldVal::text(now),
    ];
    let hash = row_hash(
        &env.chain_key,
        &link.prev_hash,
        "customer_returns",
        env.counter_id,
        link.chain_seq,
        &fields,
    )?;
    conn.execute(
        "INSERT INTO customer_returns(id, return_number, counter_id, shift_id, original_invoice_id, refund_mode, refund_amount_paisa,
            processed_by, approved_by, items_digest, chain_seq, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            return_id,
            return_number,
            env.counter_id,
            shift.id,
            inv.invoice_id,
            mode,
            refund_total,
            u.id,
            approved_by,
            items_digest,
            link.chain_seq,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    for ((it, n, refund, batch), id) in plan.iter().zip(&ids) {
        conn.execute(
            "INSERT INTO customer_return_items(id, return_id, sales_item_id, batch_id, returned_ea, refund_line_total_paisa)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, return_id, it.sales_item_id, batch, n, refund],
        )?;
        // Hard lock: the update only applies while the line still has that much left.
        let changed = conn.execute(
            "UPDATE sales_items SET returned_ea = returned_ea + ?1 WHERE id = ?2 AND returned_ea + ?1 <= sold_ea",
            params![n, it.sales_item_id],
        )?;
        if changed != 1 {
            return Err(CoreError::Invalid(format!("{}: already returned", it.label)));
        }
        append_movement(
            conn,
            env,
            &MovementInput {
                batch_id: *batch,
                medicine_id: it.medicine_id,
                movement_type: "CUSTOMER_RETURN_IN",
                qty_ea: *n,
                ref_type: "RET-INV",
                ref_number: &return_number,
                user_id: u.id,
            },
            now,
        )?;
        if is_controlled(conn, it.medicine_id)? {
            append_narcotics(
                conn,
                env,
                &NarcoticsEntry {
                    entry_type: "CUSTOMER_RETURN",
                    medicine_id: it.medicine_id,
                    batch_id: *batch,
                    qty_in_ea: *n,
                    qty_out_ea: 0,
                    ref_number: &return_number,
                    user_id: u.id,
                },
                now,
            )?;
        }
    }
    if mode == "CREDIT_ADJUST" && refund_total > 0 {
        if let Some(cid) = inv.customer_id {
            ledger::append(
                conn,
                env,
                &PartyEntry {
                    party_type: "CUSTOMER",
                    party_id: cid,
                    ref_type: "RET_INV",
                    ref_number: &return_number,
                    debit_paisa: 0,
                    credit_paisa: refund_total,
                },
                now,
            )?;
        }
    }
    if let Some(items) = &spec_for("customer_returns")?.items {
        if items_digest_for(conn, items, return_id)? != items_digest {
            return Err(CoreError::Invalid("return line digest mismatch; rolled back".into()));
        }
    }
    audit::log(
        conn,
        env,
        "CUSTOMER_RETURN",
        Some(u.id),
        &return_number,
        &format!("{} {mode} {refund_total}{}", inv.invoice_number, if full { " FULL" } else { "" }),
        now,
    )?;
    Ok(CustomerReturnResult {
        return_id,
        return_number,
        invoice_number: inv.invoice_number.clone(),
        refund_amount_paisa: refund_total,
        refund_mode: mode.to_string(),
        full_return: full,
    })
}
