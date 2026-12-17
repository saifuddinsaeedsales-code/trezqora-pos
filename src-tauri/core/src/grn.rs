//! TM01-A01 Goods Receipt (Blueprint 4): against an approved PO, strict cap (never above the ordered paid
//! quantity or the expected FOC), partial receiving, PO locks at 100 %, urgent local purchase (`URGENT_AUTO` PO
//! approved by the receiving user, audit-logged). Each GRN line creates its own batches: a paid batch and, when
//! FOC is above 0, a separate `[FOC]` batch (cost 0), so a changed cost/MRP is always a new batch. `GRN_IN` movements,
//! supplier ledger credit, narcotics receipts and a Blue Cold-Chain alert for fridge/freezer items.
use crate::app::CoreContext;
use crate::audit::{self, Env};
use crate::auth::AuthUser;
use crate::chain::{items_digest_for, items_digest_from_lines, next_link, row_hash, spec_for, FieldVal};
use crate::expiry::{local_today, parse_expiry};
use crate::ids::{next_doc_number, next_id};
use crate::ledger::{self, PartyEntry};
use crate::money;
use crate::perms;
use crate::po::{self, PoLineInput};
use crate::stock::{append_movement, append_narcotics_receipt, is_controlled, MovementInput, NarcoticsReceipt};
use crate::suppliers;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One stored GRN line (already validated).
pub struct DocLine {
    pub po_item_id: i64,
    pub medicine_id: i64,
    pub batch_number: String,
    pub expiry_date: String,
    pub drap_serial: String,
    pub received_ea: i64,
    pub received_foc_ea: i64,
    pub cost_per_ea_paisa: i64,
    pub mrp_per_ea_paisa: i64,
}

pub struct Doc<'a> {
    pub grn_number: &'a str,
    pub po_id: i64,
    pub supplier_id: i64,
    pub supplier_invoice_no: &'a str,
    pub received_by: i64,
    /// `GRN_IN` or `OPENING_IN`
    pub movement_type: &'a str,
    /// Movement ref_type: `GRN` or `GRN-OPENING`
    pub ref_type: &'a str,
}

pub struct Written {
    pub grn_id: i64,
    pub total_cost_paisa: i64,
    pub batch_ids: Vec<i64>,
}

/// Writes the chained GRN header (with items digest), lines, batches (paid + separate FOC), stock movements and
/// narcotics receipts. Shared by supplier GRNs and the opening-stock import. Call inside the posting transaction.
pub fn write_doc(conn: &Connection, env: &Env, doc: &Doc<'_>, lines: &[DocLine], now: &str) -> Result<Written> {
    if lines.is_empty() {
        return Err(CoreError::Invalid("a GRN needs at least one line".into()));
    }
    let mut total = 0i64;
    for l in lines {
        if l.received_ea < 0 || l.received_foc_ea < 0 || l.received_ea + l.received_foc_ea <= 0 {
            return Err(CoreError::Invalid("each line needs a paid or FOC quantity".into()));
        }
        total = money::add(total, money::mul(l.received_ea, l.cost_per_ea_paisa, "GRN value")?, "GRN value")?;
    }
    let grn_id = next_id(conn, "grns", env.counter_id)?;
    let first_item = next_id(conn, "grn_items", env.counter_id)?;
    let item_ids: Vec<i64> = (0..lines.len() as i64).map(|i| first_item + i).collect();
    // grn_items columns in table order (the digest hashes `SELECT *` order).
    let digest_lines: Vec<Vec<FieldVal>> = lines
        .iter()
        .zip(&item_ids)
        .map(|(l, id)| {
            vec![
                FieldVal::Int(*id),
                FieldVal::Int(grn_id),
                FieldVal::Int(l.po_item_id),
                FieldVal::Int(l.medicine_id),
                FieldVal::text(&l.batch_number),
                FieldVal::text(&l.expiry_date),
                FieldVal::text(&l.drap_serial),
                FieldVal::Int(l.received_ea),
                FieldVal::Int(l.received_foc_ea),
                FieldVal::Int(l.cost_per_ea_paisa),
                FieldVal::Int(l.mrp_per_ea_paisa),
            ]
        })
        .collect();
    let items_digest = items_digest_from_lines(&digest_lines);
    let link = next_link(conn, &env.chain_key, "grns", env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(doc.grn_number),
        FieldVal::Int(doc.po_id),
        FieldVal::Int(doc.supplier_id),
        FieldVal::text(doc.supplier_invoice_no),
        FieldVal::Int(total),
        FieldVal::Int(doc.received_by),
        FieldVal::text(&items_digest),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, "grns", env.counter_id, link.chain_seq, &fields)?;
    conn.execute(
        "INSERT INTO grns(id, grn_number, counter_id, po_id, supplier_id, supplier_invoice_no, total_cost_paisa, received_by, items_digest,
            chain_seq, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            grn_id,
            doc.grn_number,
            env.counter_id,
            doc.po_id,
            doc.supplier_id,
            doc.supplier_invoice_no,
            total,
            doc.received_by,
            items_digest,
            link.chain_seq,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    let mut batch_ids = Vec::new();
    for (l, item_id) in lines.iter().zip(&item_ids) {
        conn.execute(
            "INSERT INTO grn_items(id, grn_id, po_item_id, medicine_id, batch_number, expiry_date, drap_serial, received_ea, received_foc_ea,
                cost_per_ea_paisa, mrp_per_ea_paisa)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                item_id,
                grn_id,
                l.po_item_id,
                l.medicine_id,
                l.batch_number,
                l.expiry_date,
                l.drap_serial,
                l.received_ea,
                l.received_foc_ea,
                l.cost_per_ea_paisa,
                l.mrp_per_ea_paisa
            ],
        )?;
        let recalled: bool = conn
            .query_row(
                "SELECT 1 FROM batch_recalls WHERE medicine_id = ?1 AND batch_number = ?2",
                params![l.medicine_id, l.batch_number],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some();
        let status = if recalled { "RECALLED" } else { "ACTIVE" };
        let controlled = is_controlled(conn, l.medicine_id)?;
        // (is_foc, qty, cost): FOC stock is free, so its batch cost is 0.
        for (is_foc, qty, cost) in [(0i64, l.received_ea, l.cost_per_ea_paisa), (1, l.received_foc_ea, 0)] {
            if qty == 0 {
                continue;
            }
            let batch_id = next_id(conn, "stock_batches", env.counter_id)?;
            // The cache starts at 0; the chained movement below puts the stock in.
            conn.execute(
                "INSERT INTO stock_batches(id, medicine_id, grn_id, grn_item_id, po_item_id, batch_number, expiry_date, drap_serial, is_foc,
                    batch_status, cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, remaining_ea, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 0, ?14)",
                params![
                    batch_id,
                    l.medicine_id,
                    grn_id,
                    item_id,
                    l.po_item_id,
                    l.batch_number,
                    l.expiry_date,
                    l.drap_serial,
                    is_foc,
                    status,
                    cost,
                    l.mrp_per_ea_paisa,
                    qty,
                    now
                ],
            )?;
            append_movement(
                conn,
                env,
                &MovementInput {
                    batch_id,
                    medicine_id: l.medicine_id,
                    movement_type: doc.movement_type,
                    qty_ea: qty,
                    ref_type: doc.ref_type,
                    ref_number: doc.grn_number,
                    user_id: doc.received_by,
                },
                now,
            )?;
            if controlled {
                append_narcotics_receipt(
                    conn,
                    env,
                    &NarcoticsReceipt {
                        medicine_id: l.medicine_id,
                        batch_id,
                        qty_in_ea: qty,
                        ref_number: doc.grn_number,
                        user_id: doc.received_by,
                    },
                    now,
                )?;
            }
            batch_ids.push(batch_id);
        }
    }
    // Defence in depth: the stored lines must hash to the digest written in the chained header.
    if let Some(items) = &spec_for("grns")?.items {
        if items_digest_for(conn, items, grn_id)? != items_digest {
            return Err(CoreError::Invalid("GRN line digest mismatch; posting rolled back".into()));
        }
    }
    Ok(Written {
        grn_id,
        total_cost_paisa: total,
        batch_ids,
    })
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LineInput {
    pub po_item_id: i64,
    pub batch_number: String,
    /// `MM/YY`, `MM/YYYY` or `YYYY-MM-DD` (MM/YY = last day of month).
    pub expiry: String,
    #[serde(default)]
    pub drap_serial: String,
    pub received_ea: i64,
    #[serde(default)]
    pub received_foc_ea: i64,
    pub cost_per_ea_paisa: i64,
    pub mrp_per_ea_paisa: i64,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrnInput {
    pub po_id: i64,
    #[serde(default)]
    pub supplier_invoice_no: String,
    pub lines: Vec<LineInput>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrnResult {
    pub grn_id: i64,
    pub grn_number: String,
    pub po_number: String,
    pub po_status: String,
    pub total_cost_paisa: i64,
    pub batch_ids: Vec<i64>,
    /// Blue Cold-Chain alert: fridge/freezer items in this receipt (store them first).
    pub cold_chain_items: Vec<String>,
}

fn clean_text(s: &str, max: usize, what: &str) -> Result<String> {
    let t = s.trim();
    if t.chars().count() > max {
        return Err(CoreError::Invalid(format!("{what} is longer than {max} characters")));
    }
    Ok(t.to_string())
}

/// Validates lines against the PO items (cap per PO line across this GRN) and returns stored lines.
fn validate_lines(conn: &Connection, po_id: i64, lines: &[LineInput], today: &str) -> Result<Vec<DocLine>> {
    if lines.is_empty() {
        return Err(CoreError::Invalid("enter at least one received line".into()));
    }
    let mut add_paid: BTreeMap<i64, i64> = BTreeMap::new();
    let mut add_foc: BTreeMap<i64, i64> = BTreeMap::new();
    let mut out = Vec::with_capacity(lines.len());
    for (n, l) in lines.iter().enumerate() {
        let row = n + 1;
        let e = |m: String| CoreError::Invalid(format!("line {row}: {m}"));
        let item: Option<(i64, i64, i64, i64, i64, String)> = conn
            .query_row(
                "SELECT i.medicine_id, i.ordered_ea, i.received_ea, i.expected_foc_ea, i.received_foc_ea, m.brand_name
                 FROM po_items i JOIN medicines m ON m.id = i.medicine_id WHERE i.id = ?1 AND i.po_id = ?2",
                params![l.po_item_id, po_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let (medicine_id, ordered, received, exp_foc, rec_foc, brand) = item.ok_or_else(|| e("item is not on this PO".into()))?;
        if l.received_ea < 0 || l.received_foc_ea < 0 || l.received_ea + l.received_foc_ea == 0 {
            return Err(e("enter a paid and/or FOC quantity".into()));
        }
        let batch = clean_text(&l.batch_number, 40, "batch number").map_err(|x| e(x.to_string()))?;
        if batch.is_empty() {
            return Err(e("batch number is required".into()));
        }
        let expiry = parse_expiry(&l.expiry).map_err(|x| e(x.to_string()))?;
        if expiry.as_str() < today {
            return Err(e(format!(
                "{brand} batch {batch} expired on {expiry}; do not receive expired stock"
            )));
        }
        if l.cost_per_ea_paisa < 0 || l.mrp_per_ea_paisa <= 0 {
            return Err(e("cost must be 0 or more and MRP above 0".into()));
        }
        let paid = add_paid.entry(l.po_item_id).or_insert(0);
        *paid = money::add(*paid, l.received_ea, "quantity")?;
        if money::add(received, *paid, "quantity")? > ordered {
            return Err(e(format!(
                "{brand}: receiving {} EA would exceed the ordered {ordered} EA ({received} already received)",
                *paid
            )));
        }
        let foc = add_foc.entry(l.po_item_id).or_insert(0);
        *foc = money::add(*foc, l.received_foc_ea, "quantity")?;
        if money::add(rec_foc, *foc, "quantity")? > exp_foc {
            return Err(e(format!("{brand}: FOC {} EA would exceed the expected FOC {exp_foc} EA", *foc)));
        }
        out.push(DocLine {
            po_item_id: l.po_item_id,
            medicine_id,
            batch_number: batch,
            expiry_date: expiry,
            drap_serial: clean_text(&l.drap_serial, 120, "DRAP serial").map_err(|x| e(x.to_string()))?,
            received_ea: l.received_ea,
            received_foc_ea: l.received_foc_ea,
            cost_per_ea_paisa: l.cost_per_ea_paisa,
            mrp_per_ea_paisa: l.mrp_per_ea_paisa,
        });
    }
    Ok(out)
}

fn post_inner(ctx: &CoreContext, u: &AuthUser, input: &GrnInput, repeat_approved: bool, now: &str) -> Result<GrnResult> {
    let conn = &ctx.conn;
    let po = po::get(conn, input.po_id)?;
    if !["APPROVED_SENT", "PARTIAL"].contains(&po.status.as_str()) {
        return Err(CoreError::Invalid(format!(
            "{} is {}; only approved, open POs can be received",
            po.po_number, po.status
        )));
    }
    let supplier = suppliers::get(conn, po.supplier_id)?;
    let today = local_today(conn, now)?;
    let lines = validate_lines(conn, input.po_id, &input.lines, &today)?;
    let invoice = required_invoice(&input.supplier_invoice_no)?;
    let earlier = duplicate_invoice(conn, supplier.id, &invoice)?;
    if let (Some(g), false) = (&earlier, repeat_approved) {
        return Err(CoreError::Invalid(format!(
            "supplier invoice {invoice} from {} is already on {g}; check the bill, or the Owner PIN can accept the repeat",
            supplier.name
        )));
    }
    let grn_number = next_doc_number(conn, ctx.env.counter_id, &ctx.env.counter_code, "GRN")?;
    let w = write_doc(
        conn,
        &ctx.env,
        &Doc {
            grn_number: &grn_number,
            po_id: po.id,
            supplier_id: po.supplier_id,
            supplier_invoice_no: &invoice,
            received_by: u.id,
            movement_type: "GRN_IN",
            ref_type: "GRN",
        },
        &lines,
        now,
    )?;
    for l in &lines {
        conn.execute(
            "UPDATE po_items SET received_ea = received_ea + ?1, received_foc_ea = received_foc_ea + ?2 WHERE id = ?3",
            params![l.received_ea, l.received_foc_ea, l.po_item_id],
        )?;
    }
    let po_status = po::recalc_status(conn, po.id)?;
    if w.total_cost_paisa > 0 {
        ledger::append(
            conn,
            &ctx.env,
            &PartyEntry {
                party_type: "SUPPLIER",
                party_id: supplier.id,
                ref_type: "GRN",
                ref_number: &grn_number,
                debit_paisa: 0,
                credit_paisa: w.total_cost_paisa,
            },
            now,
        )?;
    }
    let mut cold = Vec::new();
    for l in &lines {
        let (brand, temp): (String, String) = conn.query_row(
            "SELECT brand_name, storage_temp FROM medicines WHERE id = ?1",
            params![l.medicine_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if (temp == "FRIDGE_2_8C" || temp == "FREEZER_MINUS_20C") && !cold.contains(&brand) {
            cold.push(brand);
        }
    }
    if let Some(g) = &earlier {
        audit::log(
            conn,
            &ctx.env,
            "GRN_DUPLICATE_INVOICE_ACCEPTED",
            Some(u.id),
            &grn_number,
            &format!("supplier invoice {invoice} is also on {g}; Owner PIN approval"),
            now,
        )?;
    }
    audit::log(
        conn,
        &ctx.env,
        "GRN_POSTED",
        Some(u.id),
        &grn_number,
        &format!("{} lines, {} -> {po_status}", lines.len(), po.po_number),
        now,
    )?;
    Ok(GrnResult {
        grn_id: w.grn_id,
        grn_number,
        po_number: po.po_number,
        po_status,
        total_cost_paisa: w.total_cost_paisa,
        batch_ids: w.batch_ids,
        cold_chain_items: cold,
    })
}

/// EA-35: a GRN line's MRP compared with the medicine's last paid batch MRP. A change of more than this many basis
/// points (20 %) is warned about before posting; it never blocks the GRN.
pub const MRP_WARN_BP: i64 = 2_000;

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MrpLine {
    pub medicine_id: i64,
    pub mrp_per_ea_paisa: i64,
}

/// EA-35: read-only. One warning per line whose MRP differs from the last paid batch of that medicine by more than
/// `MRP_WARN_BP`. Lines with no earlier batch, or an MRP of 0 or less (refused on post anyway), give no warning.
/// Needs `tm_grn` (the same right as posting).
pub fn mrp_check(ctx: &CoreContext, u: &AuthUser, lines: &[MrpLine]) -> Result<Vec<String>> {
    perms::has(u, perms::tm_grn, "tm_grn")?;
    let mut out = Vec::new();
    for l in lines {
        if l.mrp_per_ea_paisa <= 0 {
            continue;
        }
        let last: Option<(i64, String)> = ctx
            .conn
            .query_row(
                "SELECT b.mrp_per_ea_paisa, m.brand_name FROM stock_batches b JOIN medicines m ON m.id = b.medicine_id
                 WHERE b.medicine_id = ?1 AND b.is_foc = 0 AND b.mrp_per_ea_paisa > 0 ORDER BY b.id DESC LIMIT 1",
                params![l.medicine_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((old, brand)) = last else { continue };
        let diff_bp = (i128::from(l.mrp_per_ea_paisa) - i128::from(old)) * 10_000 / i128::from(old);
        if diff_bp.abs() > i128::from(MRP_WARN_BP) {
            let pct = diff_bp.abs() / 100;
            let dir = if diff_bp > 0 { "above" } else { "below" };
            out.push(format!(
                "{brand}: MRP Rs {} per EA is {pct}% {dir} the last batch (Rs {}); check it before posting",
                money::format_paisa(l.mrp_per_ea_paisa),
                money::format_paisa(old)
            ));
        }
    }
    Ok(out)
}

/// Posts a GRN against an approved PO, atomically. Needs `tm_grn`.
pub fn post(ctx: &CoreContext, u: &AuthUser, input: &GrnInput, now: &str) -> Result<GrnResult> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tm_grn, "tm_grn")?;
    crate::db::posting(&ctx.conn, &ctx.env, now, |_| false, || post_inner(ctx, u, input, false, now))
}

/// EA-10: posts a GRN whose supplier invoice number repeats an earlier GRN of the same supplier, approved by the Owner
/// PIN. The PIN is checked first, in its own step, so a failed attempt survives the rollback of a refused posting.
/// Without a repeat, or with an empty PIN, the PIN is not used and this is the same as `post`.
pub fn post_with_invoice_override(ctx: &CoreContext, u: &AuthUser, input: &GrnInput, owner_pin: &str, now: &str) -> Result<GrnResult> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tm_grn, "tm_grn")?;
    let supplier_id = po::get(&ctx.conn, input.po_id)?.supplier_id;
    let approved = approve_repeat(ctx, supplier_id, &input.supplier_invoice_no, owner_pin, now)?;
    crate::db::posting(&ctx.conn, &ctx.env, now, |_| false, || post_inner(ctx, u, input, approved, now))
}

/// EA-10: the urgent receive with an Owner-approved repeated supplier invoice number (see `post_with_invoice_override`).
pub fn post_urgent_with_invoice_override(
    ctx: &CoreContext,
    u: &AuthUser,
    input: &UrgentInput,
    owner_pin: &str,
    now: &str,
) -> Result<GrnResult> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tm_grn, "tm_grn")?;
    let approved = approve_repeat(ctx, input.supplier_id, &input.supplier_invoice_no, owner_pin, now)?;
    urgent_inner(ctx, u, input, approved, now)
}

/// EA-10: the Owner PIN approval for a repeated supplier invoice number, only when there is a repeat. Audit-logged as
/// `OWNER_APPROVAL` with action `GRN_DUPLICATE_INVOICE`. Returns whether a repeat was approved.
fn approve_repeat(ctx: &CoreContext, supplier_id: i64, invoice: &str, owner_pin: &str, now: &str) -> Result<bool> {
    let invoice = required_invoice(invoice)?;
    if duplicate_invoice(&ctx.conn, supplier_id, &invoice)?.is_none() {
        return Ok(false);
    }
    if owner_pin.is_empty() {
        // No override asked: the posting itself refuses the repeat and names the earlier GRN.
        return Ok(false);
    }
    let owner = crate::auth::first_owner_id(&ctx.conn)?.ok_or_else(|| CoreError::Invalid("no active Owner".into()))?;
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(&ctx.conn, now)?;
    crate::auth::approve_with_owner_pin(&ctx.conn, &ctx.env, owner, owner_pin, "GRN_DUPLICATE_INVOICE", &invoice, now)?;
    Ok(true)
}

/// EA-10: the trimmed supplier invoice number; refused when blank.
fn required_invoice(raw: &str) -> Result<String> {
    let invoice = clean_text(raw, 60, "supplier invoice number")?;
    if invoice.is_empty() {
        return Err(CoreError::Invalid(
            "the supplier invoice number is required (type it from the supplier's bill)".into(),
        ));
    }
    Ok(invoice)
}

/// EA-10: the first earlier GRN of this supplier with the same invoice number (spaces around it and letter case
/// ignored). Blank numbers on older GRNs never match.
pub fn duplicate_invoice(conn: &Connection, supplier_id: i64, invoice: &str) -> Result<Option<String>> {
    let key = invoice.trim();
    if key.is_empty() {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT grn_number FROM grns WHERE supplier_id = ?1 AND supplier_invoice_no <> ''
               AND upper(trim(supplier_invoice_no)) = upper(?2) ORDER BY id LIMIT 1",
            params![supplier_id, key],
            |r| r.get(0),
        )
        .optional()?)
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UrgentLineInput {
    pub medicine_id: i64,
    pub batch_number: String,
    pub expiry: String,
    #[serde(default)]
    pub drap_serial: String,
    pub received_ea: i64,
    #[serde(default)]
    pub received_foc_ea: i64,
    pub cost_per_ea_paisa: i64,
    pub mrp_per_ea_paisa: i64,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UrgentInput {
    pub supplier_id: i64,
    #[serde(default)]
    pub supplier_invoice_no: String,
    pub lines: Vec<UrgentLineInput>,
    /// F2: the Owner PIN that approves the `URGENT_AUTO` PO when the receiver is not the Owner; ignored for the Owner.
    #[serde(default)]
    pub owner_pin: String,
}

/// Urgent local purchase: creates an `URGENT_AUTO` PO for exactly what arrived, then receives it in the same
/// transaction (the PO ends `COMPLETED_LOCKED`). Needs `tm_grn`. The Owner approves it themself; anyone else needs
/// the Owner PIN (F2, P7), checked first in its own step like a customer return, so failed attempts survive a
/// rollback; the PO then carries the Owner as `approved_by` (audit `OWNER_APPROVAL`, action `URGENT_PO`).
pub fn post_urgent(ctx: &CoreContext, u: &AuthUser, input: &UrgentInput, now: &str) -> Result<GrnResult> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tm_grn, "tm_grn")?;
    urgent_inner(ctx, u, input, false, now)
}

fn urgent_inner(ctx: &CoreContext, u: &AuthUser, input: &UrgentInput, repeat_approved: bool, now: &str) -> Result<GrnResult> {
    let conn = &ctx.conn;
    // EA-10: a missing or repeated supplier invoice number is refused before any Owner PIN step.
    let invoice = required_invoice(&input.supplier_invoice_no)?;
    if !repeat_approved {
        if let Some(g) = duplicate_invoice(conn, input.supplier_id, &invoice)? {
            return Err(CoreError::Invalid(format!(
                "supplier invoice {invoice} from this supplier is already on {g}; check the bill, or the Owner PIN can accept the repeat"
            )));
        }
    }
    let approved_by = if u.is_owner() {
        u.id
    } else {
        if input.owner_pin.is_empty() {
            return Err(CoreError::Invalid("Owner PIN is required for an urgent receive".into()));
        }
        let owner = crate::auth::first_owner_id(conn)?.ok_or_else(|| CoreError::Invalid("no active Owner".into()))?;
        // Fail fast before the PIN step; db::posting re-checks inside the transaction.
        crate::guard::check(conn, now)?;
        crate::auth::approve_with_owner_pin(
            conn,
            &ctx.env,
            owner,
            &input.owner_pin,
            "URGENT_PO",
            &format!("URGENT GRN supplier {}", input.supplier_id),
            now,
        )?;
        owner
    };
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            suppliers::require_active(conn, input.supplier_id)?;
            if input.lines.is_empty() {
                return Err(CoreError::Invalid("enter at least one received line".into()));
            }
            let mut per_med: BTreeMap<i64, (i64, i64, i64)> = BTreeMap::new();
            for l in &input.lines {
                if l.received_ea < 0 || l.received_foc_ea < 0 {
                    return Err(CoreError::Invalid("quantities cannot be negative".into()));
                }
                let e = per_med.entry(l.medicine_id).or_insert((0, 0, l.cost_per_ea_paisa));
                e.0 = money::add(e.0, l.received_ea, "quantity")?;
                e.1 = money::add(e.1, l.received_foc_ea, "quantity")?;
            }
            if per_med.values().any(|(paid, _, _)| *paid == 0) {
                return Err(CoreError::Invalid(
                    "an urgent purchase needs a paid quantity for each medicine".into(),
                ));
            }
            let items: Vec<PoLineInput> = per_med
                .iter()
                .map(|(m, (paid, foc, cost))| PoLineInput {
                    medicine_id: *m,
                    ordered_ea: *paid,
                    expected_foc_ea: *foc,
                    expected_cost_per_ea_paisa: *cost,
                })
                .collect();
            let (po_id, po_number) = po::insert_po(
                conn,
                &ctx.env,
                &po::NewPo {
                    supplier_id: input.supplier_id,
                    po_type: "URGENT_AUTO",
                    status: "APPROVED_SENT",
                    created_by: u.id,
                    approved_by: Some(approved_by),
                },
                &items,
                now,
            )?;
            audit::log(
                conn,
                &ctx.env,
                "URGENT_PO_CREATED",
                Some(u.id),
                &po_number,
                if approved_by == u.id {
                    "approved by receiving user"
                } else {
                    "approved by the Owner (PIN)"
                },
                now,
            )?;
            let ids: BTreeMap<i64, i64> = {
                let mut st = conn.prepare("SELECT medicine_id, id FROM po_items WHERE po_id = ?1")?;
                let rows = st.query_map(params![po_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<std::result::Result<_, _>>()?
            };
            let grn = GrnInput {
                po_id,
                supplier_invoice_no: input.supplier_invoice_no.clone(),
                lines: input
                    .lines
                    .iter()
                    .map(|l| LineInput {
                        po_item_id: ids.get(&l.medicine_id).copied().unwrap_or(0),
                        batch_number: l.batch_number.clone(),
                        expiry: l.expiry.clone(),
                        drap_serial: l.drap_serial.clone(),
                        received_ea: l.received_ea,
                        received_foc_ea: l.received_foc_ea,
                        cost_per_ea_paisa: l.cost_per_ea_paisa,
                        mrp_per_ea_paisa: l.mrp_per_ea_paisa,
                    })
                    .collect(),
            };
            post_inner(ctx, u, &grn, repeat_approved, now)
        },
    )
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrnBatch {
    pub batch_id: i64,
    pub medicine_id: i64,
    pub brand_name: String,
    pub batch_number: String,
    pub expiry_date: String,
    pub is_foc: bool,
    pub batch_status: String,
    pub initial_ea: i64,
    pub remaining_ea: i64,
    pub cost_per_ea_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrnView {
    pub grn_id: i64,
    pub grn_number: String,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub po_number: String,
    pub created_at: String,
    pub total_cost_paisa: i64,
    pub batches: Vec<GrnBatch>,
}

/// GRN with its batches and what remains of each (for RET-GP). Needs `tm_grn` or `tm_supplier_return`.
pub fn get_by_number(ctx: &CoreContext, u: &AuthUser, number: &str) -> Result<GrnView> {
    if !(u.is_owner() || u.permissions.tm_grn || u.permissions.tm_supplier_return) {
        return Err(CoreError::Forbidden("needs the tm_grn or tm_supplier_return permission".into()));
    }
    let conn = &ctx.conn;
    let mut v = conn
        .query_row(
            "SELECT g.id, g.grn_number, g.supplier_id, s.name, p.po_number, g.created_at, g.total_cost_paisa
             FROM grns g JOIN suppliers s ON s.id = g.supplier_id JOIN purchase_orders p ON p.id = g.po_id WHERE g.grn_number = ?1",
            params![number.trim().to_ascii_uppercase()],
            |r| {
                Ok(GrnView {
                    grn_id: r.get(0)?,
                    grn_number: r.get(1)?,
                    supplier_id: r.get(2)?,
                    supplier_name: r.get(3)?,
                    po_number: r.get(4)?,
                    created_at: r.get(5)?,
                    total_cost_paisa: r.get(6)?,
                    batches: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid(format!("{number} not found")))?;
    let mut st = conn.prepare(
        "SELECT b.id, b.medicine_id, m.brand_name, b.batch_number, b.expiry_date, b.is_foc, b.batch_status, b.initial_ea, b.remaining_ea,
                b.cost_per_ea_paisa
         FROM stock_batches b JOIN medicines m ON m.id = b.medicine_id WHERE b.grn_id = ?1 ORDER BY b.id",
    )?;
    let rows = st.query_map(params![v.grn_id], |r| {
        Ok(GrnBatch {
            batch_id: r.get(0)?,
            medicine_id: r.get(1)?,
            brand_name: r.get(2)?,
            batch_number: r.get(3)?,
            expiry_date: r.get(4)?,
            is_foc: r.get::<_, i64>(5)? == 1,
            batch_status: r.get(6)?,
            initial_ea: r.get(7)?,
            remaining_ea: r.get(8)?,
            cost_per_ea_paisa: r.get(9)?,
        })
    })?;
    v.batches = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    if !u.is_owner() {
        // Cost stays hidden from cashiers (Blueprint 4 TI01).
        v.total_cost_paisa = 0;
        for b in &mut v.batches {
            b.cost_per_ea_paisa = 0;
        }
    }
    Ok(v)
}
