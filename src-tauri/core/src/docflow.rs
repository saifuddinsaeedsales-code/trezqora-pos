//! Document flow (SAP-grade item 4): a read-only map from one document to the documents it is linked to.
//!
//! Links (only those the schema records): PO -> GRN (`grns.po_id`); GRN -> supplier return (`supplier_returns.grn_id`);
//! supplier return -> replacement GRN (`supplier_claim_settlements`); GRN -> supplier payment
//! (`supplier_payment_allocations`); invoice -> customer return (`customer_returns.original_invoice_id`).
//! A customer receipt (CRV) is posted against the customer's account, not an invoice, so it has no document link.
//!
//! Every document is checked against the same view rule as its own screen, in Rust. A linked document the user may not
//! see is left out (only counted), and the walk never continues through it, so nothing behind it is revealed either.
//! Nothing is written: no audit row, no chain row.
use crate::app::CoreContext;
use crate::auth::AuthUser;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Stops the walk on a very busy document (a PO with many deliveries); the screen says when it stopped.
pub const MAX_NODES: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Po,
    Grn,
    SupplierReturn,
    Invoice,
    CustomerReturn,
    Payment,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind> {
        Ok(match s {
            "PO" => Kind::Po,
            "GRN" => Kind::Grn,
            "SUPPLIER_RETURN" => Kind::SupplierReturn,
            "INVOICE" => Kind::Invoice,
            "CUSTOMER_RETURN" => Kind::CustomerReturn,
            "PAYMENT" => Kind::Payment,
            _ => return Err(CoreError::Invalid(format!("unknown document kind: {s}"))),
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Po => "PO",
            Kind::Grn => "GRN",
            Kind::SupplierReturn => "SUPPLIER_RETURN",
            Kind::Invoice => "INVOICE",
            Kind::CustomerReturn => "CUSTOMER_RETURN",
            Kind::Payment => "PAYMENT",
        }
    }
    fn lookup_sql(self) -> &'static str {
        match self {
            Kind::Po => "SELECT id FROM purchase_orders WHERE po_number = ?1 AND po_type <> 'OPENING_IMPORT'",
            Kind::Grn => "SELECT id FROM grns WHERE grn_number = ?1",
            Kind::SupplierReturn => "SELECT id FROM supplier_returns WHERE gate_pass_number = ?1",
            Kind::Invoice => "SELECT id FROM sales_invoices WHERE invoice_number = ?1",
            Kind::CustomerReturn => "SELECT id FROM customer_returns WHERE return_number = ?1",
            Kind::Payment => "SELECT id FROM ledger_vouchers WHERE voucher_number = ?1",
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DocNode {
    pub kind: String,
    pub number: String,
    /// UTC timestamp as stored; the screen shows it in the shop timezone.
    pub created_at: String,
    pub party: String,
    /// Document value in paisa (PO: none, shown as null).
    pub amount_paisa: Option<i64>,
    /// PO status, voucher type, refund mode or payment mode.
    pub detail: String,
    pub is_start: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DocLink {
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DocFlow {
    pub nodes: Vec<DocNode>,
    pub links: Vec<DocLink>,
    /// Linked documents left out because this user may not view them.
    pub hidden: i64,
    /// True when the walk stopped at `MAX_NODES`.
    pub truncated: bool,
}

type Key = (Kind, i64);

struct Row {
    node: DocNode,
    /// Who made it and whether its shift is still open (for the "own document" rules).
    made_by: i64,
    shift_open: bool,
}

fn load(conn: &Connection, (kind, id): Key) -> Result<Row> {
    let sql = match kind {
        Kind::Po => {
            "SELECT p.po_number, p.created_at, s.name, NULL, p.status, p.created_by, 0
             FROM purchase_orders p JOIN suppliers s ON s.id = p.supplier_id WHERE p.id = ?1"
        }
        Kind::Grn => {
            "SELECT g.grn_number, g.created_at, s.name, g.total_cost_paisa, g.supplier_invoice_no, g.received_by, 0
             FROM grns g JOIN suppliers s ON s.id = g.supplier_id WHERE g.id = ?1"
        }
        Kind::SupplierReturn => {
            "SELECT r.gate_pass_number, r.created_at, s.name, r.total_paid_cost_paisa,
                    COALESCE((SELECT settlement_type FROM supplier_claim_settlements c WHERE c.return_id = r.id), 'OPEN CLAIM'),
                    r.created_by, 0
             FROM supplier_returns r JOIN suppliers s ON s.id = r.supplier_id WHERE r.id = ?1"
        }
        Kind::Invoice => {
            "SELECT i.invoice_number, i.created_at, COALESCE(c.name, ''), i.grand_total_paisa, i.payment_mode, i.cashier_id,
                    sh.status = 'OPEN'
             FROM sales_invoices i LEFT JOIN customers c ON c.id = i.customer_id JOIN shifts sh ON sh.id = i.shift_id
             WHERE i.id = ?1"
        }
        Kind::CustomerReturn => {
            "SELECT r.return_number, r.created_at, COALESCE(c.name, ''), r.refund_amount_paisa, r.refund_mode, r.processed_by,
                    sh.status = 'OPEN'
             FROM customer_returns r JOIN sales_invoices i ON i.id = r.original_invoice_id
             LEFT JOIN customers c ON c.id = i.customer_id JOIN shifts sh ON sh.id = r.shift_id WHERE r.id = ?1"
        }
        Kind::Payment => {
            "SELECT v.voucher_number, v.created_at,
                    COALESCE(CASE v.voucher_type WHEN 'CRV_CUSTOMER_RECEIPT' THEN c.name WHEN 'SPV_SUPPLIER_PAYMENT' THEN s.name END, ''),
                    v.amount_paisa, v.voucher_type, v.created_by, 0
             FROM ledger_vouchers v
             LEFT JOIN customers c ON v.voucher_type = 'CRV_CUSTOMER_RECEIPT' AND c.id = v.party_id
             LEFT JOIN suppliers s ON v.voucher_type = 'SPV_SUPPLIER_PAYMENT' AND s.id = v.party_id WHERE v.id = ?1"
        }
    };
    Ok(conn.query_row(sql, params![id], |r| {
        Ok(Row {
            node: DocNode {
                kind: kind.as_str().into(),
                number: r.get(0)?,
                created_at: r.get(1)?,
                party: r.get(2)?,
                amount_paisa: r.get(3)?,
                detail: r.get(4)?,
                is_start: false,
            },
            made_by: r.get(5)?,
            shift_open: r.get::<_, i64>(6)? == 1,
        })
    })?)
}

/// The view rule of each document's own screen (Owner sees everything).
fn can_view(u: &AuthUser, kind: Kind, row: &Row) -> bool {
    if u.is_owner() {
        return true;
    }
    let p = &u.permissions;
    match kind {
        // po::list
        Kind::Po => p.tp_create_po || p.tm_grn,
        // grn::get_by_number (supplier returns are made from a GRN on the same screen)
        Kind::Grn | Kind::SupplierReturn => p.tm_grn || p.tm_supplier_return,
        // F3 reprint scope: all sales with tx_view_sales, otherwise only their own while the shift is open
        Kind::Invoice | Kind::CustomerReturn => p.tx_view_sales || (row.made_by == u.id && row.shift_open),
        // finance::list_vouchers: the Owner sees all; others only the vouchers they posted
        Kind::Payment => row.made_by == u.id && (row.node.detail != "CRV_CUSTOMER_RECEIPT" || p.tf_khata_recovery),
    }
}

fn ids(conn: &Connection, sql: &str, id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare(sql)?;
    let v = st.query_map(params![id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(v)
}

fn neighbours(conn: &Connection, (kind, id): Key) -> Result<Vec<Key>> {
    let mut out = Vec::new();
    let mut add = |k: Kind, sql: &str| -> Result<()> {
        out.extend(ids(conn, sql, id)?.into_iter().map(|i| (k, i)));
        Ok(())
    };
    match kind {
        Kind::Po => add(Kind::Grn, "SELECT id FROM grns WHERE po_id = ?1 ORDER BY id")?,
        Kind::Grn => {
            add(
                Kind::Po,
                "SELECT p.id FROM grns g JOIN purchase_orders p ON p.id = g.po_id WHERE g.id = ?1 AND p.po_type <> 'OPENING_IMPORT'",
            )?;
            add(
                Kind::SupplierReturn,
                "SELECT id FROM supplier_returns WHERE grn_id = ?1 ORDER BY id",
            )?;
            add(
                Kind::SupplierReturn,
                "SELECT return_id FROM supplier_claim_settlements WHERE replacement_grn_id = ?1 ORDER BY return_id",
            )?;
            add(
                Kind::Payment,
                "SELECT voucher_id FROM supplier_payment_allocations WHERE grn_id = ?1 ORDER BY voucher_id",
            )?;
        }
        Kind::SupplierReturn => {
            add(Kind::Grn, "SELECT grn_id FROM supplier_returns WHERE id = ?1")?;
            add(
                Kind::Grn,
                "SELECT replacement_grn_id FROM supplier_claim_settlements WHERE return_id = ?1 AND replacement_grn_id IS NOT NULL",
            )?;
        }
        Kind::Invoice => add(
            Kind::CustomerReturn,
            "SELECT id FROM customer_returns WHERE original_invoice_id = ?1 ORDER BY id",
        )?,
        Kind::CustomerReturn => add(Kind::Invoice, "SELECT original_invoice_id FROM customer_returns WHERE id = ?1")?,
        Kind::Payment => add(
            Kind::Grn,
            "SELECT grn_id FROM supplier_payment_allocations WHERE voucher_id = ?1 ORDER BY grn_id",
        )?,
    }
    Ok(out)
}

fn tag(n: &DocNode) -> String {
    format!("{}:{}", n.kind, n.number)
}

/// The document flow around `number` of `kind` ("PO", "GRN", "SUPPLIER_RETURN", "INVOICE", "CUSTOMER_RETURN",
/// "PAYMENT"). The start document itself must be viewable by `u` (else Forbidden; an unknown number is Invalid "not found").
pub fn related(ctx: &CoreContext, u: &AuthUser, kind: &str, number: &str) -> Result<DocFlow> {
    let kind = Kind::parse(kind)?;
    let conn = &ctx.conn;
    let id: i64 = conn
        .query_row(kind.lookup_sql(), params![number.trim()], |r| r.get(0))
        .optional()?
        .ok_or_else(|| CoreError::Invalid(format!("{} {} not found", kind.as_str(), number.trim())))?;
    let start = load(conn, (kind, id))?;
    if !can_view(u, kind, &start) {
        return Err(CoreError::Forbidden("you may not view this document".into()));
    }
    let mut flow = DocFlow {
        nodes: Vec::new(),
        links: Vec::new(),
        hidden: 0,
        truncated: false,
    };
    // Each shown document's "KIND:number" tag, by key.
    let mut seen: BTreeMap<Key, String> = BTreeMap::new();
    let mut hidden: BTreeSet<Key> = BTreeSet::new();
    let mut links: BTreeSet<(String, String)> = BTreeSet::new();
    let mut queue: VecDeque<(Key, DocNode)> = VecDeque::new();
    let mut first = start.node;
    first.is_start = true;
    seen.insert((kind, id), tag(&first));
    queue.push_back(((kind, id), first));
    while let Some((key, node)) = queue.pop_front() {
        let here = tag(&node);
        flow.nodes.push(node);
        for nb in neighbours(conn, key)? {
            if hidden.contains(&nb) {
                continue;
            }
            if let Some(t) = seen.get(&nb) {
                links.insert(order(here.clone(), t.clone()));
                continue;
            }
            let row = load(conn, nb)?;
            if !can_view(u, nb.0, &row) {
                hidden.insert(nb);
                continue;
            }
            if seen.len() >= MAX_NODES {
                flow.truncated = true;
                continue;
            }
            let t = tag(&row.node);
            seen.insert(nb, t.clone());
            links.insert(order(here.clone(), t));
            queue.push_back((nb, row.node));
        }
    }
    flow.hidden = i64::try_from(hidden.len()).unwrap_or(i64::MAX);
    flow.links = links.into_iter().map(|(from, to)| DocLink { from, to }).collect();
    Ok(flow)
}

/// Links point along the business flow: PO -> GRN -> supplier return / payment, invoice -> customer return.
fn order(a: String, b: String) -> (String, String) {
    let rank = |t: &str| match t.split(':').next().unwrap_or("") {
        "PO" => 0,
        "GRN" => 1,
        "SUPPLIER_RETURN" | "PAYMENT" => 2,
        "INVOICE" => 3,
        "CUSTOMER_RETURN" => 4,
        _ => 5,
    };
    if rank(&b) < rank(&a) {
        (b, a)
    } else {
        (a, b)
    }
}
