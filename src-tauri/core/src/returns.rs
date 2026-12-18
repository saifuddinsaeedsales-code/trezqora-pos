//! TM01-A02 Supplier Return & Gate Pass (`RET-GP`) + claim settlement, TM01-A03 Damage/Expiry Write-Off and
//! TM01-A04 DRAP Recall (Blueprint 4). Stock leaves through chained movements; headers are chained.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{self, AuthUser};
use crate::chain::{items_digest_for, items_digest_from_lines, next_link, row_hash, spec_for, FieldVal};
use crate::ids::{next_doc_number, next_id};
use crate::ledger::{self, PartyEntry};
use crate::money;
use crate::perms;
use crate::stock::{append_movement, append_narcotics, is_controlled, MovementInput, NarcoticsEntry};
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

struct BatchRow {
    id: i64,
    medicine_id: i64,
    grn_id: i64,
    is_foc: bool,
    remaining_ea: i64,
    cost_per_ea_paisa: i64,
    batch_number: String,
}

fn batch(conn: &Connection, id: i64) -> Result<BatchRow> {
    conn.query_row(
        "SELECT id, medicine_id, grn_id, is_foc, remaining_ea, cost_per_ea_paisa, batch_number FROM stock_batches WHERE id = ?1",
        params![id],
        |r| {
            Ok(BatchRow {
                id: r.get(0)?,
                medicine_id: r.get(1)?,
                grn_id: r.get(2)?,
                is_foc: r.get::<_, i64>(3)? == 1,
                remaining_ea: r.get(4)?,
                cost_per_ea_paisa: r.get(5)?,
                batch_number: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| CoreError::Invalid("batch not found".into()))
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReturnLineInput {
    pub batch_id: i64,
    pub returned_ea: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReturnResult {
    pub return_id: i64,
    pub gate_pass_number: String,
    pub supplier_id: i64,
    pub total_paid_cost_paisa: i64,
    pub paid_ea: i64,
    pub foc_ea: i64,
}

/// F4: above this paid value (integer paisa, free goods excluded) a non-Owner's supplier return needs the Owner PIN.
pub fn pin_limit_paisa(conn: &Connection) -> Result<i64> {
    Ok(
        conn.query_row("SELECT supplier_return_pin_above_paisa FROM app_settings WHERE id = 1", [], |r| {
            r.get(0)
        })?,
    )
}

/// Paid value of the lines as entered (quantity x batch cost, FOC excluded); the full checks run in the posting.
fn paid_value(conn: &Connection, lines: &[ReturnLineInput]) -> Result<i64> {
    let mut total = 0i64;
    for l in lines {
        let b = batch(conn, l.batch_id)?;
        if !b.is_foc && l.returned_ea > 0 {
            total = money::add(
                total,
                money::mul(l.returned_ea, b.cost_per_ea_paisa, "return value")?,
                "return value",
            )?;
        }
    }
    Ok(total)
}

/// RET-GP by GRN number: each quantity <= what remains of that GRN's batch; Paid vs FOC split; immediate
/// `SUPPLIER_RETURN_OUT`; creates a pending claim. Needs `tm_supplier_return`. F4: when the user is not the Owner and
/// the paid value is above the Owner's limit, the Owner PIN is needed (own step, `OWNER_APPROVAL`, failed attempts kept).
pub fn post_supplier_return(
    ctx: &CoreContext,
    u: &AuthUser,
    grn_number: &str,
    lines: &[ReturnLineInput],
    owner_pin: &str,
    now: &str,
) -> Result<ReturnResult> {
    perms::write_in(
        ctx,
        u,
        crate::entitlement::Module::Purchasing,
        perms::tm_supplier_return,
        "tm_supplier_return",
    )?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    let mut approved = u.is_owner();
    if !approved && paid_value(conn, lines)? > pin_limit_paisa(conn)? {
        if owner_pin.is_empty() {
            return Err(CoreError::Invalid(format!(
                "Owner PIN is required: this return is above Rs {}",
                money::format_paisa(pin_limit_paisa(conn)?)
            )));
        }
        let owner = auth::first_owner_id(conn)?.ok_or_else(|| CoreError::Invalid("no active Owner".into()))?;
        // Fail fast before the PIN step; db::posting re-checks inside the transaction.
        crate::guard::check(conn, now)?;
        auth::approve_with_owner_pin(
            conn,
            env,
            owner,
            owner_pin,
            "SUPPLIER_RETURN",
            &format!("RET-GP {}", grn_number.trim().to_ascii_uppercase()),
            now,
        )?;
        approved = true;
    }
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let (grn_id, supplier_id, supplier_code): (i64, i64, String) = conn
                .query_row(
                    "SELECT g.id, g.supplier_id, s.supplier_code FROM grns g JOIN suppliers s ON s.id = g.supplier_id WHERE g.grn_number = ?1",
                    params![grn_number.trim().to_ascii_uppercase()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| CoreError::Invalid(format!("{grn_number} not found")))?;
            if supplier_code == "SYS-OPENING" {
                return Err(CoreError::Invalid(
                    "opening stock has no supplier to return to; use a write-off".into(),
                ));
            }
            if lines.is_empty() {
                return Err(CoreError::Invalid("enter at least one batch to return".into()));
            }
            let mut per_batch: BTreeMap<i64, i64> = BTreeMap::new();
            for l in lines {
                if l.returned_ea <= 0 {
                    return Err(CoreError::Invalid("return quantities must be above 0".into()));
                }
                let t = per_batch.entry(l.batch_id).or_insert(0);
                *t = money::add(*t, l.returned_ea, "quantity")?;
            }
            let mut rows = Vec::new();
            let (mut total, mut paid_ea, mut foc_ea) = (0i64, 0i64, 0i64);
            for (bid, qty) in &per_batch {
                let b = batch(conn, *bid)?;
                if b.grn_id != grn_id {
                    return Err(CoreError::Invalid(format!("batch {} is not from {grn_number}", b.batch_number)));
                }
                if *qty > b.remaining_ea {
                    return Err(CoreError::Invalid(format!(
                        "batch {}: return {qty} EA is more than the {} EA remaining",
                        b.batch_number, b.remaining_ea
                    )));
                }
                if b.is_foc {
                    foc_ea += qty;
                } else {
                    paid_ea += qty;
                    total = money::add(total, money::mul(*qty, b.cost_per_ea_paisa, "return value")?, "return value")?;
                }
                rows.push((b, *qty));
            }
            if !approved && total > pin_limit_paisa(conn)? {
                return Err(CoreError::Invalid("Owner PIN is required for this return".into()));
            }
            let number = next_doc_number(conn, env.counter_id, &env.counter_code, "RET-GP")?;
            let return_id = next_id(conn, "supplier_returns", env.counter_id)?;
            let first = next_id(conn, "supplier_return_items", env.counter_id)?;
            // supplier_return_items columns in table order.
            let digest = items_digest_from_lines(
                &rows
                    .iter()
                    .enumerate()
                    .map(|(i, (b, q))| {
                        vec![
                            FieldVal::Int(first + i as i64),
                            FieldVal::Int(return_id),
                            FieldVal::Int(b.id),
                            FieldVal::Int(b.medicine_id),
                            FieldVal::Int(i64::from(b.is_foc)),
                            FieldVal::Int(*q),
                            FieldVal::Int(b.cost_per_ea_paisa),
                        ]
                    })
                    .collect::<Vec<_>>(),
            );
            let table = "supplier_returns";
            let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
            let fields = [
                FieldVal::text(&number),
                FieldVal::Int(grn_id),
                FieldVal::Int(supplier_id),
                FieldVal::Int(total),
                FieldVal::Int(u.id),
                FieldVal::text(&digest),
                FieldVal::text(now),
            ];
            let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
            conn.execute(
                "INSERT INTO supplier_returns(id, gate_pass_number, counter_id, grn_id, supplier_id, total_paid_cost_paisa, created_by, items_digest,
                    chain_seq, prev_hash, row_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![return_id, number, env.counter_id, grn_id, supplier_id, total, u.id, digest, link.chain_seq, link.prev_hash, hash, now],
            )?;
            for (i, (b, q)) in rows.iter().enumerate() {
                conn.execute(
                    "INSERT INTO supplier_return_items(id, return_id, batch_id, medicine_id, is_foc, returned_ea, cost_per_ea_paisa)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        first + i as i64,
                        return_id,
                        b.id,
                        b.medicine_id,
                        i64::from(b.is_foc),
                        q,
                        b.cost_per_ea_paisa
                    ],
                )?;
                append_movement(
                    conn,
                    env,
                    &MovementInput {
                        batch_id: b.id,
                        medicine_id: b.medicine_id,
                        movement_type: "SUPPLIER_RETURN_OUT",
                        qty_ea: -q,
                        ref_type: "RET-GP",
                        ref_number: &number,
                        user_id: u.id,
                    },
                    now,
                )?;
                if is_controlled(conn, b.medicine_id)? {
                    append_narcotics(
                        conn,
                        env,
                        &NarcoticsEntry {
                            entry_type: "SUPPLIER_RETURN",
                            medicine_id: b.medicine_id,
                            batch_id: b.id,
                            qty_in_ea: 0,
                            qty_out_ea: *q,
                            ref_number: &number,
                            user_id: u.id,
                        },
                        now,
                    )?;
                }
            }
            if let Some(items) = &spec_for(table)?.items {
                if items_digest_for(conn, items, return_id)? != digest {
                    return Err(CoreError::Invalid("return line digest mismatch; rolled back".into()));
                }
            }
            audit::log(
                conn,
                env,
                "SUPPLIER_RETURN_POSTED",
                Some(u.id),
                &number,
                &format!("{grn_number}: paid {paid_ea} EA, FOC {foc_ea} EA"),
                now,
            )?;
            Ok(ReturnResult {
                return_id,
                gate_pass_number: number,
                supplier_id,
                total_paid_cost_paisa: total,
                paid_ea,
                foc_ea,
            })
        },
    )
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SettlementInput {
    pub return_id: i64,
    /// CREDIT_NOTE | REPLACEMENT
    pub settlement_type: String,
    #[serde(default)]
    pub credit_amount_paisa: i64,
    #[serde(default)]
    pub replacement_grn_id: Option<i64>,
    #[serde(default)]
    pub notes: String,
}

/// Owner settles a pending RET-GP claim once: CREDIT_NOTE (0 < amount <= returned paid cost; supplier balance
/// debited) or REPLACEMENT (optionally linked to the replacement GRN from the same supplier).
pub fn settle_claim(ctx: &CoreContext, u: &AuthUser, input: &SettlementInput, now: &str) -> Result<i64> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Purchasing, "settling supplier claims")?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let (number, supplier_id, paid): (String, i64, i64) = conn
                .query_row(
                    "SELECT gate_pass_number, supplier_id, total_paid_cost_paisa FROM supplier_returns WHERE id = ?1",
                    params![input.return_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| CoreError::Invalid("supplier return not found".into()))?;
            let settled: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM supplier_claim_settlements WHERE return_id = ?1",
                    params![input.return_id],
                    |r| r.get(0),
                )
                .optional()?;
            if settled.is_some() {
                return Err(CoreError::Invalid(format!("{number} is already settled")));
            }
            let notes = input.notes.trim();
            if notes.chars().count() > 300 {
                return Err(CoreError::Invalid("notes are longer than 300 characters".into()));
            }
            let (credit, replacement) = match input.settlement_type.as_str() {
                "CREDIT_NOTE" => {
                    if input.credit_amount_paisa <= 0 || input.credit_amount_paisa > paid {
                        return Err(CoreError::Invalid(format!(
                            "credit must be above 0 and at most the returned paid cost ({})",
                            money::format_paisa(paid)
                        )));
                    }
                    (input.credit_amount_paisa, None)
                }
                "REPLACEMENT" => {
                    if let Some(g) = input.replacement_grn_id {
                        let sup: Option<i64> = conn
                            .query_row("SELECT supplier_id FROM grns WHERE id = ?1", params![g], |r| r.get(0))
                            .optional()?;
                        if sup != Some(supplier_id) {
                            return Err(CoreError::Invalid("the replacement GRN must be from the same supplier".into()));
                        }
                    }
                    (0, input.replacement_grn_id)
                }
                _ => return Err(CoreError::Invalid("settlement must be CREDIT_NOTE or REPLACEMENT".into())),
            };
            let table = "supplier_claim_settlements";
            let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
            let fields = [
                FieldVal::Int(input.return_id),
                FieldVal::text(&input.settlement_type),
                FieldVal::Int(credit),
                FieldVal::opt_int(replacement),
                FieldVal::Int(u.id),
                FieldVal::text(notes),
                FieldVal::text(now),
            ];
            let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
            let id = next_id(conn, table, env.counter_id)?;
            conn.execute(
                "INSERT INTO supplier_claim_settlements(id, return_id, counter_id, settlement_type, credit_amount_paisa, replacement_grn_id,
                    settled_by, notes, chain_seq, prev_hash, row_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![id, input.return_id, env.counter_id, input.settlement_type, credit, replacement, u.id, notes, link.chain_seq, link.prev_hash, hash, now],
            )?;
            if credit > 0 {
                ledger::append(
                    conn,
                    env,
                    &PartyEntry {
                        party_type: "SUPPLIER",
                        party_id: supplier_id,
                        ref_type: "RET_GP_CREDIT",
                        ref_number: &number,
                        debit_paisa: credit,
                        credit_paisa: 0,
                    },
                    now,
                )?;
            }
            audit::log(
                conn,
                env,
                "SUPPLIER_CLAIM_SETTLED",
                Some(u.id),
                &number,
                &input.settlement_type,
                now,
            )?;
            Ok(id)
        },
    )
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub return_id: i64,
    pub gate_pass_number: String,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub total_paid_cost_paisa: i64,
    pub claim_status: String,
    pub settled_credit_paisa: i64,
}

/// `v_supplier_claims` (Owner: values are cost data).
pub fn list_claims(ctx: &CoreContext, u: &AuthUser, pending_only: bool) -> Result<Vec<Claim>> {
    perms::owner(u, "supplier claims")?;
    let mut st = ctx.conn.prepare(
        "SELECT c.return_id, c.gate_pass_number, c.supplier_id, s.name, c.total_paid_cost_paisa, c.claim_status, c.settled_credit_paisa
         FROM v_supplier_claims c JOIN suppliers s ON s.id = c.supplier_id
         WHERE (?1 = 0 OR c.claim_status = 'PENDING_CLAIM') ORDER BY c.return_id DESC",
    )?;
    let rows = st.query_map(params![i64::from(pending_only)], |r| {
        Ok(Claim {
            return_id: r.get(0)?,
            gate_pass_number: r.get(1)?,
            supplier_id: r.get(2)?,
            supplier_name: r.get(3)?,
            total_paid_cost_paisa: r.get(4)?,
            claim_status: r.get(5)?,
            settled_credit_paisa: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// ------------------------------------------------------------------ write-off

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WriteOffInput {
    pub batch_id: i64,
    pub qty_ea: i64,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WriteOffResult {
    pub writeoff_number: String,
    pub cost_value_paisa: i64,
}

/// Damage/expiry write-off: Owner PIN + mandatory reason; `stock_writeoffs` + `WRITEOFF_OUT`; controlled drugs
/// also write a narcotics `WRITEOFF` row. The PIN is checked in its own step (failed attempts persist).
pub fn write_off(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &WriteOffInput, now: &str) -> Result<WriteOffResult> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "write-offs")?;
    let reason = input.reason.trim();
    if reason.is_empty() || reason.chars().count() > 300 {
        return Err(CoreError::Invalid("a write-off reason is required (up to 300 characters)".into()));
    }
    let conn = &ctx.conn;
    let env = &ctx.env;
    let b = batch(conn, input.batch_id)?;
    if input.qty_ea <= 0 || input.qty_ea > b.remaining_ea {
        return Err(CoreError::Invalid(format!(
            "write-off must be 1 to {} EA for batch {}",
            b.remaining_ea, b.batch_number
        )));
    }
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(conn, now)?;
    auth::approve_with_owner_pin(conn, env, u.id, owner_pin, "STOCK_WRITEOFF", &b.batch_number, now)?;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let b = batch(conn, input.batch_id)?;
            let value = money::mul(input.qty_ea, b.cost_per_ea_paisa, "write-off value")?;
            let number = next_doc_number(conn, env.counter_id, &env.counter_code, "WO")?;
            let table = "stock_writeoffs";
            let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
            let fields = [
                FieldVal::text(&number),
                FieldVal::Int(b.id),
                FieldVal::Int(b.medicine_id),
                FieldVal::Int(input.qty_ea),
                FieldVal::Int(value),
                FieldVal::text(reason),
                FieldVal::Int(u.id),
                FieldVal::text(now),
            ];
            let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
            let id = next_id(conn, table, env.counter_id)?;
            conn.execute(
                "INSERT INTO stock_writeoffs(id, writeoff_number, counter_id, batch_id, medicine_id, qty_ea, cost_value_paisa, reason,
                    approved_by_owner_id, chain_seq, prev_hash, row_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    id,
                    number,
                    env.counter_id,
                    b.id,
                    b.medicine_id,
                    input.qty_ea,
                    value,
                    reason,
                    u.id,
                    link.chain_seq,
                    link.prev_hash,
                    hash,
                    now
                ],
            )?;
            append_movement(
                conn,
                env,
                &MovementInput {
                    batch_id: b.id,
                    medicine_id: b.medicine_id,
                    movement_type: "WRITEOFF_OUT",
                    qty_ea: -input.qty_ea,
                    ref_type: "WO",
                    ref_number: &number,
                    user_id: u.id,
                },
                now,
            )?;
            if is_controlled(conn, b.medicine_id)? {
                append_narcotics(
                    conn,
                    env,
                    &NarcoticsEntry {
                        entry_type: "WRITEOFF",
                        medicine_id: b.medicine_id,
                        batch_id: b.id,
                        qty_in_ea: 0,
                        qty_out_ea: input.qty_ea,
                        ref_number: &number,
                        user_id: u.id,
                    },
                    now,
                )?;
            }
            audit::log(conn, env, "STOCK_WRITTEN_OFF", Some(u.id), &number, reason, now)?;
            Ok(WriteOffResult {
                writeoff_number: number,
                cost_value_paisa: value,
            })
        },
    )
}

// ------------------------------------------------------------------ DRAP recall

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecallInput {
    pub recall_ref: String,
    pub medicine_id: i64,
    pub batch_number: String,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecalledBatch {
    pub batch_id: i64,
    pub medicine_id: i64,
    pub brand_name: String,
    pub batch_number: String,
    pub expiry_date: String,
    pub is_foc: bool,
    pub remaining_ea: i64,
    pub recall_ref: String,
}

/// Records a DRAP recall: matching batches (medicine + batch number) become `RECALLED` (never selectable), the
/// recall is kept so later GRNs of that batch arrive `RECALLED` too, and an audit row is written. Owner only.
pub fn record_recall(ctx: &CoreContext, u: &AuthUser, input: &RecallInput, now: &str) -> Result<Vec<RecalledBatch>> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "DRAP recalls")?;
    let (rref, batch_no, reason) = (input.recall_ref.trim(), input.batch_number.trim(), input.reason.trim());
    if rref.is_empty() || rref.chars().count() > 60 || batch_no.is_empty() || batch_no.chars().count() > 40 {
        return Err(CoreError::Invalid(
            "recall reference (up to 60) and batch number (up to 40) are required".into(),
        ));
    }
    if reason.is_empty() || reason.chars().count() > 300 {
        return Err(CoreError::Invalid("a recall reason is required (up to 300 characters)".into()));
    }
    let conn = &ctx.conn;
    let env = &ctx.env;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let code: String = conn
                .query_row(
                    "SELECT product_code FROM medicines WHERE id = ?1",
                    params![input.medicine_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| CoreError::Invalid("medicine not found".into()))?;
            let dup: Option<i64> = conn
                .query_row("SELECT 1 FROM batch_recalls WHERE recall_ref = ?1", params![rref], |r| r.get(0))
                .optional()?;
            if dup.is_some() {
                return Err(CoreError::Invalid(format!("recall {rref} is already recorded")));
            }
            conn.execute(
                "INSERT INTO batch_recalls(id, recall_ref, medicine_id, batch_number, reason, created_by, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![next_id(conn, "batch_recalls", env.counter_id)?, rref, input.medicine_id, batch_no, reason, u.id, now],
            )?;
            let n = conn.execute(
                "UPDATE stock_batches SET batch_status = 'RECALLED' WHERE medicine_id = ?1 AND batch_number = ?2 AND batch_status <> 'RECALLED'",
                params![input.medicine_id, batch_no],
            )?;
            audit::log(
                conn,
                env,
                "DRAP_RECALL",
                Some(u.id),
                rref,
                &format!("{code} batch {batch_no}: {n} batch(es) recalled. {reason}"),
                now,
            )?;
            Ok(())
        },
    )?;
    recall_radar(ctx, u)
}

/// Recalled batches that still hold stock (the Radar list to pull back). Owner or `ti_view_stock`.
pub fn recall_radar(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<RecalledBatch>> {
    perms::has(u, perms::ti_view_stock, "ti_view_stock")?;
    let mut st = ctx.conn.prepare(
        "SELECT b.id, b.medicine_id, m.brand_name, b.batch_number, b.expiry_date, b.is_foc, b.remaining_ea,
                COALESCE((SELECT r.recall_ref FROM batch_recalls r WHERE r.medicine_id = b.medicine_id AND r.batch_number = b.batch_number ORDER BY r.id LIMIT 1), '')
         FROM stock_batches b JOIN medicines m ON m.id = b.medicine_id
         WHERE b.batch_status = 'RECALLED' AND b.remaining_ea > 0 ORDER BY m.brand_name, b.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(RecalledBatch {
            batch_id: r.get(0)?,
            medicine_id: r.get(1)?,
            brand_name: r.get(2)?,
            batch_number: r.get(3)?,
            expiry_date: r.get(4)?,
            is_foc: r.get::<_, i64>(5)? == 1,
            remaining_ea: r.get(6)?,
            recall_ref: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StockBatch {
    pub batch_id: i64,
    pub batch_number: String,
    pub expiry_date: String,
    pub is_foc: bool,
    pub batch_status: String,
    pub remaining_ea: i64,
    pub cost_per_ea_paisa: i64,
    pub grn_number: String,
}

/// Batches of one medicine that still hold stock (write-off picker). Owner only: shows cost.
pub fn batches_with_stock(ctx: &CoreContext, u: &AuthUser, medicine_id: i64) -> Result<Vec<StockBatch>> {
    perms::owner(u, "batch cost details")?;
    let mut st = ctx.conn.prepare(
        "SELECT b.id, b.batch_number, b.expiry_date, b.is_foc, b.batch_status, b.remaining_ea, b.cost_per_ea_paisa, g.grn_number
         FROM stock_batches b JOIN grns g ON g.id = b.grn_id WHERE b.medicine_id = ?1 AND b.remaining_ea > 0 ORDER BY b.expiry_date, b.id",
    )?;
    let rows = st.query_map(params![medicine_id], |r| {
        Ok(StockBatch {
            batch_id: r.get(0)?,
            batch_number: r.get(1)?,
            expiry_date: r.get(2)?,
            is_foc: r.get::<_, i64>(3)? == 1,
            batch_status: r.get(4)?,
            remaining_ea: r.get(5)?,
            cost_per_ea_paisa: r.get(6)?,
            grn_number: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// ------------------------------------------------------------------ EA-12: batch hold / release, recall release

/// EA-12: a reason of 1 to 300 characters.
fn required_reason(reason: &str) -> Result<&str> {
    let r = reason.trim();
    if r.is_empty() || r.chars().count() > 300 {
        return Err(CoreError::Invalid("a reason is required (up to 300 characters)".into()));
    }
    Ok(r)
}

/// EA-12: puts one batch ON HOLD (`QUARANTINE`): FEFO never picks it, so it is never sold, until the Owner releases it.
/// Owner, reason and Owner PIN (`OWNER_APPROVAL` `BATCH_HOLD`, checked first so a wrong PIN counts); logged as
/// `BATCH_HELD` (reference `BATCH-<id>`) in the chained audit log. Only an `ACTIVE` batch can be held.
pub fn hold_batch(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, batch_id: i64, reason: &str, now: &str) -> Result<()> {
    set_hold(ctx, u, owner_pin, batch_id, reason, true, now)
}

/// EA-12: RELEASES a held batch (`QUARANTINE` -> `ACTIVE`), same rules as `hold_batch`; logged as `BATCH_RELEASED`.
pub fn release_batch(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, batch_id: i64, reason: &str, now: &str) -> Result<()> {
    set_hold(ctx, u, owner_pin, batch_id, reason, false, now)
}

fn set_hold(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, batch_id: i64, reason: &str, hold: bool, now: &str) -> Result<()> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "batch hold and release")?;
    let reason = required_reason(reason)?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    let (from, to, action, event) = if hold {
        ("ACTIVE", "QUARANTINE", "BATCH_HOLD", "BATCH_HELD")
    } else {
        ("QUARANTINE", "ACTIVE", "BATCH_RELEASE", "BATCH_RELEASED")
    };
    let check = |conn: &Connection| -> Result<BatchRow> {
        let b = batch(conn, batch_id)?;
        let st: String = conn.query_row("SELECT batch_status FROM stock_batches WHERE id = ?1", params![batch_id], |r| {
            r.get(0)
        })?;
        if st != from {
            return Err(CoreError::Invalid(match (hold, st.as_str()) {
                (true, "QUARANTINE") => format!("batch {} is already on hold", b.batch_number),
                (true, "RECALLED") => format!("batch {} is recalled; it cannot be sold already", b.batch_number),
                (true, _) => format!("batch {} cannot be put on hold ({st})", b.batch_number),
                (false, _) => format!("batch {} is not on hold", b.batch_number),
            }));
        }
        Ok(b)
    };
    let b = check(conn)?;
    let reference = format!("BATCH-{batch_id}");
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(conn, now)?;
    auth::approve_with_owner_pin(conn, env, u.id, owner_pin, action, &reference, now)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            check(conn)?;
            conn.execute(
                "UPDATE stock_batches SET batch_status = ?1 WHERE id = ?2 AND batch_status = ?3",
                params![to, batch_id, from],
            )?;
            audit::log(
                conn,
                env,
                event,
                Some(u.id),
                &reference,
                &format!("batch {} ({} EA): {from} -> {to}. Reason: {reason}", b.batch_number, b.remaining_ea),
                now,
            )?;
            Ok(())
        },
    )
}

/// EA-12: a recall is released once its `DRAP_RECALL_RELEASED` row is in the chained audit log (synced to every
/// counter). The `batch_recalls` row itself never changes.
fn recall_released(conn: &Connection, recall_ref: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM audit_log WHERE event_type = 'DRAP_RECALL_RELEASED' AND reference_code = ?1 LIMIT 1",
            params![recall_ref],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// EA-12: a recall that is not released covers this medicine + batch number (new GRNs of it arrive `RECALLED`).
pub(crate) fn recall_stands(conn: &Connection, medicine_id: i64, batch_number: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM batch_recalls r WHERE r.medicine_id = ?1 AND r.batch_number = ?2 AND NOT EXISTS (
                 SELECT 1 FROM audit_log a WHERE a.event_type = 'DRAP_RECALL_RELEASED' AND a.reference_code = r.recall_ref)
             LIMIT 1",
            params![medicine_id, batch_number],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// EA-12: releases a DRAP recall that DRAP has withdrawn. Owner, reason and Owner PIN (`OWNER_APPROVAL`
/// `DRAP_RECALL_RELEASE`); logged as `DRAP_RECALL_RELEASED`. Batches of that medicine + batch number go back to
/// `ACTIVE`, or to `QUARANTINE` when the Owner had them on hold before the recall, unless another recall of the same
/// batch still stands. Later GRNs of that batch arrive `ACTIVE`.
pub fn release_recall(
    ctx: &CoreContext,
    u: &AuthUser,
    owner_pin: &str,
    recall_ref: &str,
    reason: &str,
    now: &str,
) -> Result<Vec<RecalledBatch>> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "DRAP recalls")?;
    let reason = required_reason(reason)?;
    let rref = recall_ref.trim();
    let conn = &ctx.conn;
    let env = &ctx.env;
    let check = |conn: &Connection| -> Result<(i64, String)> {
        let row: (i64, String) = conn
            .query_row(
                "SELECT medicine_id, batch_number FROM batch_recalls WHERE recall_ref = ?1",
                params![rref],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| CoreError::Invalid(format!("recall {rref} not found")))?;
        if recall_released(conn, rref)? {
            return Err(CoreError::Invalid(format!("recall {rref} is already released")));
        }
        Ok(row)
    };
    check(conn)?;
    crate::guard::check(conn, now)?;
    auth::approve_with_owner_pin(conn, env, u.id, owner_pin, "DRAP_RECALL_RELEASE", rref, now)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let (med, batch_no) = check(conn)?;
            audit::log(
                conn,
                env,
                "DRAP_RECALL_RELEASED",
                Some(u.id),
                rref,
                &format!("batch {batch_no}. Reason: {reason}"),
                now,
            )?;
            if recall_stands(conn, med, &batch_no)? {
                return Ok(()); // another recall of the same batch still stands
            }
            let ids: Vec<i64> = {
                let mut st = conn
                    .prepare("SELECT id FROM stock_batches WHERE medicine_id = ?1 AND batch_number = ?2 AND batch_status = 'RECALLED'")?;
                let rows = st.query_map(params![med, batch_no], |r| r.get(0))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            };
            for id in ids {
                // A batch the Owner held before the recall goes back on hold, not on sale.
                let last: Option<String> = conn
                    .query_row(
                        "SELECT event_type FROM audit_log WHERE event_type IN ('BATCH_HELD', 'BATCH_RELEASED') AND reference_code = ?1
                         ORDER BY created_at DESC, id DESC LIMIT 1",
                        params![format!("BATCH-{id}")],
                        |r| r.get(0),
                    )
                    .optional()?;
                let to = if last.as_deref() == Some("BATCH_HELD") {
                    "QUARANTINE"
                } else {
                    "ACTIVE"
                };
                conn.execute(
                    "UPDATE stock_batches SET batch_status = ?1 WHERE id = ?2 AND batch_status = 'RECALLED'",
                    params![to, id],
                )?;
            }
            Ok(())
        },
    )?;
    recall_radar(ctx, u)
}
