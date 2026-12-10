//! TP01 Smart Procurement (Blueprint 4): manual PO `DRAFT -> (Owner PIN) APPROVED_SENT -> PARTIAL ->
//! COMPLETED_LOCKED` (or `CANCELLED` with a reason), velocity Auto-PO (`AUTO_DRAFT`), PO PDF and the
//! WhatsApp share queue (`WHATSAPP_PO_PDF`).
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{self, AuthUser};
use crate::expiry::local_today;
use crate::ids::{next_doc_number, next_id};
use crate::money;
use crate::pdf::{self, Line};
use crate::perms;
use crate::suppliers;
use crate::util::add_secs;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

pub const OPEN_STATUSES: &[&str] = &["DRAFT", "AUTO_DRAFT", "APPROVED_SENT", "PARTIAL"];
const MAX_LINE_EA: i64 = 10_000_000;

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PoLineInput {
    pub medicine_id: i64,
    pub ordered_ea: i64,
    #[serde(default)]
    pub expected_foc_ea: i64,
    #[serde(default)]
    pub expected_cost_per_ea_paisa: i64,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PoInput {
    pub supplier_id: i64,
    pub items: Vec<PoLineInput>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PoLine {
    pub id: i64,
    pub medicine_id: i64,
    pub product_code: String,
    pub brand_name: String,
    pub strength: String,
    pub storage_temp: String,
    pub ea_per_box: i64,
    pub ordered_ea: i64,
    pub expected_foc_ea: i64,
    pub received_ea: i64,
    pub received_foc_ea: i64,
    pub expected_cost_per_ea_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Po {
    pub id: i64,
    pub po_number: String,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub po_type: String,
    pub status: String,
    pub created_by: i64,
    pub approved_by: Option<i64>,
    pub approved_at: Option<String>,
    pub pdf_path: String,
    pub cancel_reason: String,
    pub created_at: String,
    pub expected_total_paisa: i64,
    pub items: Vec<PoLine>,
}

fn validate_lines(conn: &Connection, items: &[PoLineInput]) -> Result<()> {
    if items.is_empty() {
        return Err(CoreError::Invalid("a PO needs at least one medicine".into()));
    }
    let mut seen = BTreeSet::new();
    for it in items {
        if !seen.insert(it.medicine_id) {
            return Err(CoreError::Invalid("a medicine appears twice on the PO; combine the lines".into()));
        }
        if !(1..=MAX_LINE_EA).contains(&it.ordered_ea) {
            return Err(CoreError::Invalid(format!(
                "ordered quantity must be between 1 and {MAX_LINE_EA} EA"
            )));
        }
        if !(0..=MAX_LINE_EA).contains(&it.expected_foc_ea) {
            return Err(CoreError::Invalid("FOC quantity is out of range".into()));
        }
        if it.expected_cost_per_ea_paisa < 0 {
            return Err(CoreError::Invalid("expected cost cannot be negative".into()));
        }
        money::mul(it.ordered_ea, it.expected_cost_per_ea_paisa, "line value")?;
        let ok: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM medicines WHERE id = ?1 AND is_active = 1",
                params![it.medicine_id],
                |r| r.get(0),
            )
            .optional()?;
        if ok.is_none() {
            return Err(CoreError::Invalid("a PO medicine is missing or inactive".into()));
        }
    }
    Ok(())
}

fn insert_lines(conn: &Connection, counter_id: i64, po_id: i64, items: &[PoLineInput]) -> Result<()> {
    for it in items {
        let id = next_id(conn, "po_items", counter_id)?;
        conn.execute(
            "INSERT INTO po_items(id, po_id, medicine_id, ordered_ea, expected_foc_ea, expected_cost_per_ea_paisa) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, po_id, it.medicine_id, it.ordered_ea, it.expected_foc_ea, it.expected_cost_per_ea_paisa],
        )?;
    }
    Ok(())
}

pub(crate) struct NewPo<'a> {
    pub supplier_id: i64,
    pub po_type: &'a str,
    pub status: &'a str,
    pub created_by: i64,
    pub approved_by: Option<i64>,
}

/// Inserts a PO header + lines inside the caller's transaction. Returns (id, number).
pub(crate) fn insert_po(
    conn: &Connection,
    env: &crate::audit::Env,
    p: &NewPo<'_>,
    items: &[PoLineInput],
    now: &str,
) -> Result<(i64, String)> {
    let number = next_doc_number(conn, env.counter_id, &env.counter_code, "PO")?;
    let id = next_id(conn, "purchase_orders", env.counter_id)?;
    conn.execute(
        "INSERT INTO purchase_orders(id, po_number, supplier_id, po_type, status, created_by, approved_by, approved_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            number,
            p.supplier_id,
            p.po_type,
            p.status,
            p.created_by,
            p.approved_by,
            p.approved_by.map(|_| now),
            now
        ],
    )?;
    insert_lines(conn, env.counter_id, id, items)?;
    Ok((id, number))
}

/// Manual PO in `DRAFT`. Needs `tp_create_po` (Owner always has it).
pub fn create_draft(ctx: &CoreContext, u: &AuthUser, input: &PoInput, now: &str) -> Result<Po> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tp_create_po, "tp_create_po")?;
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            suppliers::require_active(conn, input.supplier_id)?;
            validate_lines(conn, &input.items)?;
            let (id, number) = insert_po(
                conn,
                &ctx.env,
                &NewPo {
                    supplier_id: input.supplier_id,
                    po_type: "MANUAL",
                    status: "DRAFT",
                    created_by: u.id,
                    approved_by: None,
                },
                &input.items,
                now,
            )?;
            audit::log(
                conn,
                &ctx.env,
                "PO_CREATED",
                Some(u.id),
                &number,
                &format!("{} lines", input.items.len()),
                now,
            )?;
            get(conn, id)
        },
    )
}

/// Replaces supplier and lines of a `DRAFT` / `AUTO_DRAFT` PO (Owner review of Auto-PO quantities).
pub fn update_draft(ctx: &CoreContext, u: &AuthUser, id: i64, input: &PoInput, now: &str) -> Result<Po> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tp_create_po, "tp_create_po")?;
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let po = get(conn, id)?;
            if !["DRAFT", "AUTO_DRAFT"].contains(&po.status.as_str()) {
                return Err(CoreError::Invalid(format!(
                    "{} is {} and can no longer be edited",
                    po.po_number, po.status
                )));
            }
            suppliers::require_active(conn, input.supplier_id)?;
            validate_lines(conn, &input.items)?;
            conn.execute(
                "UPDATE purchase_orders SET supplier_id = ?1 WHERE id = ?2",
                params![input.supplier_id, id],
            )?;
            conn.execute("DELETE FROM po_items WHERE po_id = ?1", params![id])?;
            insert_lines(conn, ctx.env.counter_id, id, &input.items)?;
            audit::log(
                conn,
                &ctx.env,
                "PO_EDITED",
                Some(u.id),
                &po.po_number,
                &format!("{} lines", input.items.len()),
                now,
            )?;
            get(conn, id)
        },
    )
}

/// Owner PIN approval: `DRAFT`/`AUTO_DRAFT` -> `APPROVED_SENT`, queues the WhatsApp share and writes the PDF.
/// The PIN is checked in its own step (failed attempts persist). A PDF failure does not undo the approval;
/// the PDF can be regenerated from the share action.
pub fn approve(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, id: i64, now: &str) -> Result<Po> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Purchasing, "approving purchase orders")?;
    let conn = &ctx.conn;
    let po = get(conn, id)?;
    if !["DRAFT", "AUTO_DRAFT"].contains(&po.status.as_str()) {
        return Err(CoreError::Invalid(format!(
            "{} is {} and cannot be approved",
            po.po_number, po.status
        )));
    }
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(conn, now)?;
    auth::approve_with_owner_pin(conn, &ctx.env, u.id, owner_pin, "PO_APPROVE", &po.po_number, now)?;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let changed = conn.execute(
                "UPDATE purchase_orders SET status = 'APPROVED_SENT', approved_by = ?1, approved_at = ?2 WHERE id = ?3 AND status IN ('DRAFT', 'AUTO_DRAFT')",
                params![u.id, now, id],
            )?;
            if changed != 1 {
                return Err(CoreError::Invalid("the PO changed while approving; reload it".into()));
            }
            suppliers::require_active(conn, po.supplier_id)?;
            conn.execute(
                "INSERT INTO offline_job_queue(id, job_type, payload_json, next_attempt_at, created_at) VALUES (?1, 'WHATSAPP_PO_PDF', ?2, ?3, ?3)",
                params![
                    next_id(conn, "offline_job_queue", ctx.env.counter_id)?,
                    serde_json::json!({ "po_id": id, "po_number": po.po_number }).to_string(),
                    now
                ],
            )?;
            audit::log(conn, &ctx.env, "PO_APPROVED", Some(u.id), &po.po_number, &po.status, now)?;
            Ok(())
        },
    )?;
    let _ = write_pdf(ctx, id);
    get(conn, id)
}

/// Cancels with a mandatory reason. Drafts: `tp_create_po`. Approved POs: Owner only, and only before any receipt.
pub fn cancel(ctx: &CoreContext, u: &AuthUser, id: i64, reason: &str, now: &str) -> Result<Po> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tp_create_po, "tp_create_po")?;
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 300 {
        return Err(CoreError::Invalid("a cancel reason is required (up to 300 characters)".into()));
    }
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let po = get(conn, id)?;
            match po.status.as_str() {
                "DRAFT" | "AUTO_DRAFT" => {}
                "APPROVED_SENT" => perms::owner(u, "cancelling an approved PO")?,
                s => return Err(CoreError::Invalid(format!("{} is {s} and cannot be cancelled", po.po_number))),
            }
            if po.items.iter().any(|i| i.received_ea > 0 || i.received_foc_ea > 0) {
                return Err(CoreError::Invalid("goods were already received on this PO".into()));
            }
            conn.execute(
                "UPDATE purchase_orders SET status = 'CANCELLED', cancel_reason = ?1 WHERE id = ?2",
                params![reason, id],
            )?;
            conn.execute(
                "UPDATE offline_job_queue SET status = 'FAILED', last_error = 'PO cancelled'
                 WHERE job_type = 'WHATSAPP_PO_PDF' AND status = 'PENDING' AND json_extract(payload_json, '$.po_id') = ?1",
                params![id],
            )?;
            audit::log(conn, &ctx.env, "PO_CANCELLED", Some(u.id), &po.po_number, reason, now)?;
            get(conn, id)
        },
    )
}

/// After receipts: `PARTIAL` while any paid quantity is outstanding, `COMPLETED_LOCKED` at 100 %.
/// FOC shortfalls do not hold a PO open.
pub(crate) fn recalc_status(conn: &Connection, po_id: i64) -> Result<String> {
    let (outstanding, received): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(ordered_ea - received_ea), 0), COALESCE(SUM(received_ea + received_foc_ea), 0) FROM po_items WHERE po_id = ?1",
        params![po_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let status = if outstanding == 0 {
        "COMPLETED_LOCKED"
    } else if received > 0 {
        "PARTIAL"
    } else {
        "APPROVED_SENT"
    };
    conn.execute("UPDATE purchase_orders SET status = ?1 WHERE id = ?2", params![status, po_id])?;
    Ok(status.to_string())
}

pub fn get(conn: &Connection, id: i64) -> Result<Po> {
    let mut po = conn
        .query_row(
            "SELECT p.id, p.po_number, p.supplier_id, s.name, p.po_type, p.status, p.created_by, p.approved_by, p.approved_at, p.pdf_path,
                    p.cancel_reason, p.created_at
             FROM purchase_orders p JOIN suppliers s ON s.id = p.supplier_id WHERE p.id = ?1",
            params![id],
            |r| {
                Ok(Po {
                    id: r.get(0)?,
                    po_number: r.get(1)?,
                    supplier_id: r.get(2)?,
                    supplier_name: r.get(3)?,
                    po_type: r.get(4)?,
                    status: r.get(5)?,
                    created_by: r.get(6)?,
                    approved_by: r.get(7)?,
                    approved_at: r.get(8)?,
                    pdf_path: r.get(9)?,
                    cancel_reason: r.get(10)?,
                    created_at: r.get(11)?,
                    expected_total_paisa: 0,
                    items: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("purchase order not found".into()))?;
    let mut st = conn.prepare(
        "SELECT i.id, i.medicine_id, m.product_code, m.brand_name, m.strength, m.storage_temp, m.ea_per_box, i.ordered_ea, i.expected_foc_ea,
                i.received_ea, i.received_foc_ea, i.expected_cost_per_ea_paisa
         FROM po_items i JOIN medicines m ON m.id = i.medicine_id WHERE i.po_id = ?1 ORDER BY i.id",
    )?;
    let rows = st.query_map(params![id], |r| {
        Ok(PoLine {
            id: r.get(0)?,
            medicine_id: r.get(1)?,
            product_code: r.get(2)?,
            brand_name: r.get(3)?,
            strength: r.get(4)?,
            storage_temp: r.get(5)?,
            ea_per_box: r.get(6)?,
            ordered_ea: r.get(7)?,
            expected_foc_ea: r.get(8)?,
            received_ea: r.get(9)?,
            received_foc_ea: r.get(10)?,
            expected_cost_per_ea_paisa: r.get(11)?,
        })
    })?;
    po.items = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut total = 0i64;
    for i in &po.items {
        total = money::add(
            total,
            money::mul(i.ordered_ea, i.expected_cost_per_ea_paisa, "PO value")?,
            "PO value",
        )?;
    }
    po.expected_total_paisa = total;
    Ok(po)
}

/// Lookup by number (Omni-Bar `TM PO-104`).
pub fn get_by_number(conn: &Connection, number: &str) -> Result<Po> {
    let id: i64 = conn
        .query_row(
            "SELECT id FROM purchase_orders WHERE po_number = ?1",
            params![number.trim().to_ascii_uppercase()],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid(format!("{number} not found")))?;
    get(conn, id)
}

/// PO list (TP01/TM01). Readers: Owner, `tp_create_po` or `tm_grn` (receiving needs the approved POs).
pub fn list(ctx: &CoreContext, u: &AuthUser, status: Option<&str>) -> Result<Vec<Po>> {
    if !(u.is_owner() || u.permissions.tp_create_po || u.permissions.tm_grn) {
        return Err(CoreError::Forbidden("needs the tp_create_po or tm_grn permission".into()));
    }
    let ids: Vec<i64> = {
        let mut st = ctx.conn.prepare(
            "SELECT id FROM purchase_orders WHERE po_type <> 'OPENING_IMPORT' AND (?1 IS NULL OR status = ?1) ORDER BY id DESC LIMIT 500",
        )?;
        let rows = st.query_map(params![status], |r| r.get(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    ids.into_iter().map(|id| get(&ctx.conn, id)).collect()
}

// ------------------------------------------------------------------ PDF + WhatsApp share

fn pdf_dir(ctx: &CoreContext) -> PathBuf {
    ctx.paths.data_dir.join("PurchaseOrders")
}

/// Renders the PO as an English PDF (`PO-XXXX.pdf`) and records its path.
pub fn render_pdf(conn: &Connection, po: &Po) -> Result<Vec<u8>> {
    let (name, addr, phone): (String, String, String) = conn.query_row(
        "SELECT pharmacy_name, pharmacy_address, pharmacy_phone FROM app_settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let sup = suppliers::get(conn, po.supplier_id)?;
    // Shop-local time (Settings timezone), never UTC; the stored timestamps stay UTC.
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let stamp = po.approved_at.clone().unwrap_or_else(|| po.created_at.clone());
    let date_text = crate::expiry::local_datetime(&stamp, &tz)?[..16].to_string();
    let mut lines = vec![
        Line::bold(name, 16),
        Line::plain(format!("{addr}  {phone}")),
        Line::plain(""),
        Line::bold(format!("PURCHASE ORDER {}", po.po_number), 13),
        Line::plain(format!("Date: {}   Status: {}", date_text, po.status)),
        Line::plain(format!(
            "Supplier: {} ({})  WhatsApp: {}",
            sup.name, sup.supplier_code, sup.whatsapp_phone
        )),
        Line::plain(""),
        Line::bold(
            format!(
                "{}{}{}{}{}{}",
                pdf::col("#", 4),
                pdf::col("Code", 10),
                pdf::col("Item", 34),
                pdf::col("Qty EA", 10),
                pdf::col("FOC EA", 9),
                "Rate PKR"
            ),
            10,
        ),
    ];
    for (i, it) in po.items.iter().enumerate() {
        lines.push(Line::plain(format!(
            "{}{}{}{}{}{}",
            pdf::col(&(i + 1).to_string(), 4),
            pdf::col(&it.product_code, 10),
            pdf::col(&format!("{} {}", it.brand_name, it.strength), 34),
            pdf::col(&it.ordered_ea.to_string(), 10),
            pdf::col(&it.expected_foc_ea.to_string(), 9),
            money::format_paisa(it.expected_cost_per_ea_paisa)
        )));
    }
    lines.push(Line::plain(""));
    lines.push(Line::bold(
        format!("Expected total PKR {}", money::format_paisa(po.expected_total_paisa)),
        11,
    ));
    lines.push(Line::plain(
        "Please quote this PO number on your invoice. Quantities are in EA (single units).",
    ));
    Ok(pdf::build(&lines))
}

pub fn write_pdf(ctx: &CoreContext, id: i64) -> Result<PathBuf> {
    let po = get(&ctx.conn, id)?;
    let bytes = render_pdf(&ctx.conn, &po)?;
    let dir = pdf_dir(ctx);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.pdf", po.po_number));
    std::fs::write(&path, bytes)?;
    ctx.conn.execute(
        "UPDATE purchase_orders SET pdf_path = ?1 WHERE id = ?2",
        params![path.to_string_lossy().to_string(), id],
    )?;
    Ok(path)
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `https://wa.me/<digits>?text=...` pre-addressed chat link (WhatsApp links cannot attach files).
pub fn whatsapp_link(phone_digits: &str, po_number: &str, pharmacy: &str) -> Result<String> {
    if phone_digits.is_empty() || !phone_digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CoreError::Invalid("the supplier has no WhatsApp number".into()));
    }
    let text = format!("Assalam-o-Alaikum. Please find Purchase Order {po_number} from {pharmacy}. The PDF follows in this chat.");
    Ok(format!("https://wa.me/{phone_digits}?text={}", url_encode(&text)))
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShareInfo {
    pub po_number: String,
    pub wa_url: String,
    pub pdf_path: String,
}

/// Prepares the share (re-writes the PDF if it is missing) and marks the queued job done. The caller opens the
/// link and reveals the PDF; if that fails it can call again (the job is re-opened by `requeue_share`).
pub fn share(ctx: &CoreContext, u: &AuthUser, id: i64, now: &str) -> Result<ShareInfo> {
    perms::has(u, perms::tp_create_po, "tp_create_po")?;
    let po = get(&ctx.conn, id)?;
    if !["APPROVED_SENT", "PARTIAL", "COMPLETED_LOCKED"].contains(&po.status.as_str()) {
        return Err(CoreError::Invalid("only approved POs can be shared".into()));
    }
    let path = if po.pdf_path.is_empty() || !std::path::Path::new(&po.pdf_path).exists() {
        write_pdf(ctx, id)?
    } else {
        PathBuf::from(&po.pdf_path)
    };
    let sup = suppliers::get(&ctx.conn, po.supplier_id)?;
    let pharmacy: String = ctx
        .conn
        .query_row("SELECT pharmacy_name FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let wa_url = whatsapp_link(&sup.whatsapp_phone, &po.po_number, &pharmacy)?;
    ctx.conn.execute(
        "UPDATE offline_job_queue SET status = 'COMPLETED', attempts = attempts + 1, last_error = ''
         WHERE job_type = 'WHATSAPP_PO_PDF' AND status = 'PENDING' AND json_extract(payload_json, '$.po_id') = ?1",
        params![id],
    )?;
    audit::log(
        &ctx.conn,
        &ctx.env,
        "PO_SHARED",
        Some(u.id),
        &po.po_number,
        "whatsapp link opened",
        now,
    )?;
    Ok(ShareInfo {
        po_number: po.po_number,
        wa_url,
        pdf_path: path.to_string_lossy().to_string(),
    })
}

/// Puts a share back in the queue (offline, or the link could not be opened), retrying after 15 minutes.
pub fn requeue_share(ctx: &CoreContext, u: &AuthUser, id: i64, error: &str, now: &str) -> Result<()> {
    perms::has(u, perms::tp_create_po, "tp_create_po")?;
    let po = get(&ctx.conn, id)?;
    ctx.conn.execute(
        "INSERT INTO offline_job_queue(id, job_type, payload_json, attempts, next_attempt_at, last_error, created_at)
         VALUES (?1, 'WHATSAPP_PO_PDF', ?2, 1, ?3, ?4, ?5)",
        params![
            next_id(&ctx.conn, "offline_job_queue", ctx.env.counter_id)?,
            serde_json::json!({ "po_id": id, "po_number": po.po_number }).to_string(),
            add_secs(now, 15 * 60)?,
            error.chars().take(200).collect::<String>(),
            now
        ],
    )?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingShare {
    pub job_id: i64,
    pub po_id: i64,
    pub po_number: String,
    pub attempts: i64,
    pub last_error: String,
}

pub fn pending_shares(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<PendingShare>> {
    perms::has(u, perms::tp_create_po, "tp_create_po")?;
    let mut st = ctx.conn.prepare(
        "SELECT id, json_extract(payload_json, '$.po_id'), json_extract(payload_json, '$.po_number'), attempts, last_error
         FROM offline_job_queue WHERE job_type = 'WHATSAPP_PO_PDF' AND status = 'PENDING' ORDER BY id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(PendingShare {
            job_id: r.get(0)?,
            po_id: r.get(1)?,
            po_number: r.get(2)?,
            attempts: r.get(3)?,
            last_error: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// ------------------------------------------------------------------ velocity Auto-PO

/// Days of cover below which an item is reordered, and the cover a reorder aims for.
pub const TRIGGER_COVER_DAYS: i64 = 7;
pub const TARGET_COVER_DAYS: i64 = 30;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Velocity {
    pub sold_7: i64,
    pub sold_15: i64,
    pub sold_30: i64,
}

/// The fastest of the three windows as (sold, days): compared exactly by cross-multiplication (i128, no overflow).
pub fn peak_rate(v: &Velocity) -> (i64, i64) {
    let mut best = (v.sold_30.max(0), 30i64);
    for cand in [(v.sold_15.max(0), 15i64), (v.sold_7.max(0), 7i64)] {
        if i128::from(cand.0) * i128::from(best.1) > i128::from(best.0) * i128::from(cand.1) {
            best = cand;
        }
    }
    best
}

/// Integer reorder rule. Trigger: stock <= min_stock, or days of cover (at the peak rate) < 7.
/// Target: the larger of 30 days of cover (rounded up) and 2 x min_stock. Order = target - stock, rounded up
/// to whole boxes. Returns None when no order is needed. Intermediates use i128; a result outside i64 is an error.
pub fn recommend(stock_ea: i64, min_stock_ea: i64, v: &Velocity, ea_per_box: i64) -> Result<Option<(i64, String)>> {
    let (sold, days) = peak_rate(v);
    let (s, d, stock, min) = (i128::from(sold), i128::from(days), i128::from(stock_ea), i128::from(min_stock_ea));
    let low_cover = sold > 0 && stock * d < s * i128::from(TRIGGER_COVER_DAYS);
    let low_stock = stock_ea <= min_stock_ea;
    if !low_cover && !low_stock {
        return Ok(None);
    }
    let need = (s * i128::from(TARGET_COVER_DAYS) + d - 1) / d;
    let short = need.max(min * 2) - stock;
    if short <= 0 {
        return Ok(None);
    }
    let per_box = i128::from(ea_per_box.max(1));
    let qty =
        i64::try_from((short + per_box - 1) / per_box * per_box).map_err(|_| CoreError::Invalid("reorder quantity is too large".into()))?;
    let reason = if low_stock {
        format!("stock {stock_ea} EA at or below minimum {min_stock_ea}")
    } else {
        format!("{stock_ea} EA covers under {TRIGGER_COVER_DAYS} days at {sold} EA per {days} days")
    };
    Ok(Some((qty, reason)))
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoPoResult {
    pub created: Vec<Po>,
    /// Items that need ordering but have no default supplier.
    pub skipped_no_supplier: Vec<String>,
}

/// Active medicines with no open PO line (the Auto-PO candidates). The NOT EXISTS probe uses `idx_po_items_medicine`.
pub(crate) const AUTO_PO_CANDIDATES_SQL: &str =
    "SELECT m.id, m.product_code, m.min_stock_ea, m.ea_per_box, m.default_supplier_id FROM medicines m
             WHERE m.is_active = 1 AND NOT EXISTS (
                SELECT 1 FROM po_items i JOIN purchase_orders p ON p.id = i.po_id
                WHERE i.medicine_id = m.id AND p.status IN ('DRAFT', 'AUTO_DRAFT', 'APPROVED_SENT', 'PARTIAL'))
             ORDER BY m.id";

/// Latest paid-batch cost of one medicine (`idx_batches_medicine`).
pub(crate) const LAST_COST_SQL: &str =
    "SELECT cost_per_ea_paisa FROM stock_batches WHERE medicine_id = ?1 AND is_foc = 0 ORDER BY id DESC LIMIT 1";

/// Units sold (net of returns) per medicine over the last 7, 15 and 30 days, in ONE grouped pass (R0, F-02).
/// CROSS JOIN fixes the loop order: invoices by date first (range on `idx_invoices_created`), then their lines. Replaces
/// three per-medicine scans of `sales_items`: the cost now follows the last 30 days of invoices (`idx_invoices_created`)
/// instead of the whole sales history. The window rule is unchanged: an invoice counts when `created_at >= now - N days`.
pub(crate) const VELOCITY_SQL: &str = "SELECT si.medicine_id,
                COALESCE(SUM(CASE WHEN inv.created_at >= ?1 THEN si.sold_ea - si.returned_ea ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN inv.created_at >= ?2 THEN si.sold_ea - si.returned_ea ELSE 0 END), 0),
                COALESCE(SUM(si.sold_ea - si.returned_ea), 0)
         FROM sales_invoices inv CROSS JOIN sales_items si ON si.invoice_id = inv.id
         WHERE inv.created_at >= ?3
         GROUP BY si.medicine_id";

pub(crate) fn velocity_map(conn: &Connection, now: &str) -> Result<HashMap<i64, Velocity>> {
    let (s7, s15, s30) = (
        add_secs(now, -7 * 86_400)?,
        add_secs(now, -15 * 86_400)?,
        add_secs(now, -30 * 86_400)?,
    );
    let mut st = conn.prepare(VELOCITY_SQL)?;
    let rows = st.query_map(params![s7, s15, s30], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            Velocity {
                sold_7: r.get(1)?,
                sold_15: r.get(2)?,
                sold_30: r.get(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<std::result::Result<HashMap<_, _>, _>>()?)
}

/// Sellable stock per medicine in one pass: ACTIVE batches not yet expired on the local date (same rule as `sellable_stock`).
pub(crate) fn sellable_map(conn: &Connection, today_local: &str) -> Result<HashMap<i64, i64>> {
    let mut st = conn.prepare(
        "SELECT medicine_id, COALESCE(SUM(remaining_ea), 0) FROM stock_batches
         WHERE batch_status = 'ACTIVE' AND expiry_date >= ?1 GROUP BY medicine_id",
    )?;
    let rows = st.query_map(params![today_local], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    Ok(rows.collect::<std::result::Result<HashMap<_, _>, _>>()?)
}

/// Sellable stock: ACTIVE batches not yet expired on the local date (paid and FOC).
pub fn sellable_stock(conn: &Connection, medicine_id: i64, today_local: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(remaining_ea), 0) FROM stock_batches WHERE medicine_id = ?1 AND batch_status = 'ACTIVE' AND expiry_date >= ?2",
        params![medicine_id, today_local],
        |r| r.get(0),
    )?)
}

/// One Auto-PO line as seen in the read snapshot. Nothing here is trusted at write time: `finish` recomputes it.
#[derive(Clone, Debug)]
struct PlanLine {
    medicine_id: i64,
    velocity: Velocity,
}

/// What the off-lock read pass found (R0, F-05): the medicines that looked like they need ordering.
#[derive(Debug)]
pub struct AutoPoPlan {
    lines: Vec<PlanLine>,
    /// Items that need ordering but have no active default supplier (as of the snapshot).
    skipped: Vec<String>,
}

impl AutoPoPlan {
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

/// Auto-PO in three steps so the heavy reads never hold the application lock (R0, F-05):
/// `prepare` (under the lock: role check) -> `execute` (worker thread, read-only connection, ONE read transaction =
/// one consistent snapshot) -> `finish` (under the lock: re-validates every line against current data, then writes).
pub struct AutoPoJob {
    read: crate::db::ReadHandle,
    now: String,
    today: String,
}

pub fn prepare_auto_pos(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<AutoPoJob> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tp_create_po, "tp_create_po")?;
    Ok(AutoPoJob {
        read: crate::db::ReadHandle::new(&ctx.paths.db_path(), &ctx.db_key),
        now: now.to_string(),
        today: local_today(&ctx.conn, now)?,
    })
}

impl AutoPoJob {
    /// Pure reads, one snapshot (a single deferred read transaction on a read-only connection: later POS commits are
    /// invisible to it, so the candidates, velocity and stock all describe the same moment).
    pub fn execute(&self) -> Result<AutoPoPlan> {
        let conn = self.read.open()?;
        conn.execute_batch("BEGIN")?;
        let r = (|| -> Result<AutoPoPlan> {
            let meds: Vec<(i64, String, i64, i64, Option<i64>)> = {
                let mut st = conn.prepare(AUTO_PO_CANDIDATES_SQL)?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            };
            let velocity = velocity_map(&conn, &self.now)?;
            crate::test_seams::auto_po_read_pause(); // empty in a normal build; lets a test freeze the read here
            let sellable = sellable_map(&conn, &self.today)?;
            let mut lines = Vec::new();
            let mut skipped = Vec::new();
            for (id, code, min_stock, per_box, supplier) in meds {
                let v = velocity.get(&id).cloned().unwrap_or(Velocity {
                    sold_7: 0,
                    sold_15: 0,
                    sold_30: 0,
                });
                let stock = sellable.get(&id).copied().unwrap_or(0);
                if recommend(stock, min_stock, &v, per_box)?.is_some() {
                    let ok = match supplier {
                        Some(s) => suppliers::require_active(&conn, s).is_ok(),
                        None => false,
                    };
                    if ok {
                        lines.push(PlanLine {
                            medicine_id: id,
                            velocity: v,
                        });
                    } else {
                        skipped.push(code);
                    }
                }
            }
            Ok(AutoPoPlan { lines, skipped })
        })();
        let _ = conn.execute_batch("ROLLBACK");
        r
    }
}

/// Under the application lock. The snapshot is only a shortlist: each line is re-read from the live data inside the
/// posting savepoint (still a candidate, i.e. active and no open PO; current stock, minimum, box size, supplier and
/// last cost), and the order quantity is recomputed from that. A line that no longer needs ordering is dropped, so a
/// sale, GRN or another PO that landed while the read pass ran can never produce a stale or duplicate order.
pub fn finish_auto_pos(ctx: &CoreContext, u: &AuthUser, plan: AutoPoPlan, now: &str) -> Result<AutoPoResult> {
    perms::write_in(ctx, u, crate::entitlement::Module::Purchasing, perms::tp_create_po, "tp_create_po")?;
    let conn = &ctx.conn;
    let today = local_today(conn, now)?;
    let live_sql = AUTO_PO_CANDIDATES_SQL.replace("ORDER BY m.id", "AND m.id = ?1");
    let created = crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let mut by_supplier: BTreeMap<i64, Vec<PoLineInput>> = BTreeMap::new();
            for line in &plan.lines {
                let live: Option<(i64, i64, Option<i64>)> = conn
                    .query_row(&live_sql, params![line.medicine_id], |r| Ok((r.get(2)?, r.get(3)?, r.get(4)?)))
                    .optional()?;
                let Some((min_stock, per_box, Some(supplier))) = live else {
                    continue;
                };
                if suppliers::require_active(conn, supplier).is_err() {
                    continue;
                }
                let stock = sellable_stock(conn, line.medicine_id, &today)?;
                let Some((qty, _)) = recommend(stock, min_stock, &line.velocity, per_box)? else {
                    continue;
                };
                let cost: i64 = conn
                    .query_row(LAST_COST_SQL, params![line.medicine_id], |r| r.get(0))
                    .optional()?
                    .unwrap_or(0);
                by_supplier.entry(supplier).or_default().push(PoLineInput {
                    medicine_id: line.medicine_id,
                    ordered_ea: qty,
                    expected_foc_ea: 0,
                    expected_cost_per_ea_paisa: cost,
                });
            }
            let mut ids = Vec::new();
            for (supplier, lines) in &by_supplier {
                let (id, number) = insert_po(
                    conn,
                    &ctx.env,
                    &NewPo {
                        supplier_id: *supplier,
                        po_type: "AUTO_VELOCITY",
                        status: "AUTO_DRAFT",
                        created_by: u.id,
                        approved_by: None,
                    },
                    lines,
                    now,
                )?;
                audit::log(
                    conn,
                    &ctx.env,
                    "AUTO_PO_DRAFTED",
                    Some(u.id),
                    &number,
                    &format!("{} lines", lines.len()),
                    now,
                )?;
                ids.push(id);
            }
            ids.into_iter().map(|id| get(conn, id)).collect::<Result<Vec<_>>>()
        },
    )?;
    Ok(AutoPoResult {
        created,
        skipped_no_supplier: plan.skipped,
    })
}

/// One-call form for callers that already hold the lock (tests); the app shell uses prepare / execute / finish.
pub fn generate_auto_pos(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<AutoPoResult> {
    let plan = prepare_auto_pos(ctx, u, now)?.execute()?;
    finish_auto_pos(ctx, u, plan, now)
}

/// The previous per-medicine rule, kept only as the oracle that proves `velocity_map` returns identical numbers.
#[cfg(test)]
pub(crate) fn sold_since(conn: &Connection, medicine_id: i64, since: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(si.sold_ea - si.returned_ea), 0) FROM sales_items si JOIN sales_invoices inv ON inv.id = si.invoice_id
         WHERE si.medicine_id = ?1 AND inv.created_at >= ?2",
        params![medicine_id, since],
        |r| r.get(0),
    )?)
}
