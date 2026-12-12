//! Full Audit & Hash-Chain Verifier (Blueprint 1.4 cross-checks, TV01). It only reads and reports: any failure
//! raises the Red Tamper Alert and nothing is ever repaired silently.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::chain::{self, ChainKey};
use crate::{perms, Result};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// CHAIN | PAYMENTS | STOCK | PARTY_BALANCE | NARCOTICS | RETURNS | TOTALS | MOVEMENTS | SHIFT | GRN | LINKS
    pub kind: String,
    pub detail: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VerifierReport {
    pub ok: bool,
    pub chains_checked: usize,
    pub rows_checked: i64,
    pub issues: Vec<Issue>,
}

fn issue(kind: &str, detail: String) -> Issue {
    Issue {
        kind: kind.to_string(),
        detail,
    }
}

fn collect(
    conn: &Connection,
    sql: &str,
    kind: &str,
    fmt: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<String>,
    out: &mut Vec<Issue>,
) -> Result<()> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| fmt(r))?;
    for d in rows {
        out.push(issue(kind, d?));
    }
    Ok(())
}

/// Runs every cross-check on a database. Pure read.
pub fn verify(conn: &Connection, key: &ChainKey) -> Result<VerifierReport> {
    let mut issues = Vec::new();
    let reports = chain::verify_all(conn, key)?;
    let rows_checked = reports.iter().map(|r| r.rows).sum();
    for r in &reports {
        for i in &r.issues {
            issues.push(issue("CHAIN", format!("{} {}: {:?}", r.counter_code, r.table, i)));
        }
    }
    collect(
        conn,
        "SELECT i.invoice_number, i.grand_total_paisa, COALESCE(SUM(p.amount_paisa), 0) FROM sales_invoices i
         LEFT JOIN invoice_payments p ON p.invoice_id = i.id GROUP BY i.id HAVING COALESCE(SUM(p.amount_paisa), 0) <> i.grand_total_paisa",
        "PAYMENTS",
        |r| {
            Ok(format!(
                "{}: payments {} <> total {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(1)?
            ))
        },
        &mut issues,
    )?;
    collect(
        conn,
        "SELECT batch_id, medicine_id, cached_ea, movement_sum_ea FROM v_stock_discrepancies ORDER BY batch_id",
        "STOCK",
        |r| {
            Ok(format!(
                "batch {} (medicine {}): cached {} EA, movements {} EA",
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?
            ))
        },
        &mut issues,
    )?;
    collect(
        conn,
        "SELECT c.customer_code, c.current_balance_paisa, COALESCE((SELECT SUM(debit_paisa - credit_paisa) FROM party_ledger_entries e
            WHERE e.party_type = 'CUSTOMER' AND e.party_id = c.id), 0) AS led FROM customers c WHERE c.current_balance_paisa <> led",
        "PARTY_BALANCE",
        |r| {
            Ok(format!(
                "customer {}: balance {} <> ledger {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        },
        &mut issues,
    )?;
    collect(
        conn,
        "SELECT s.supplier_code, s.current_balance_paisa, COALESCE((SELECT SUM(credit_paisa - debit_paisa) FROM party_ledger_entries e
            WHERE e.party_type = 'SUPPLIER' AND e.party_id = s.id), 0) AS led FROM suppliers s WHERE s.current_balance_paisa <> led",
        "PARTY_BALANCE",
        |r| {
            Ok(format!(
                "supplier {}: balance {} <> ledger {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        },
        &mut issues,
    )?;
    collect(
        conn,
        "SELECT m.product_code,
            COALESCE((SELECT SUM(qty_in_ea - qty_out_ea) FROM narcotics_register n WHERE n.medicine_id = m.id), 0) AS reg,
            COALESCE((SELECT SUM(remaining_ea) FROM stock_batches b WHERE b.medicine_id = m.id), 0) AS stk
         FROM medicines m WHERE m.is_controlled_drug = 1 AND reg <> stk",
        "NARCOTICS",
        |r| {
            Ok(format!(
                "{}: register {} EA <> stock {} EA",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        },
        &mut issues,
    )?;
    // A1 (P11): the `returned_ea` cache on each sale line (outside the hash) = Σ its posted customer-return items.
    collect(
        conn,
        "SELECT i.invoice_number, s.id, s.returned_ea, COALESCE(r.ret, 0)
         FROM sales_items s JOIN sales_invoices i ON i.id = s.invoice_id
         LEFT JOIN (SELECT sales_item_id, SUM(returned_ea) AS ret FROM customer_return_items GROUP BY sales_item_id) r
           ON r.sales_item_id = s.id
         WHERE s.returned_ea <> COALESCE(r.ret, 0) ORDER BY s.id",
        "RETURNS",
        |r| {
            Ok(format!(
                "{} line {}: cached {} EA returned <> returns {} EA",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?
            ))
        },
        &mut issues,
    )?;
    control_totals(conn, &mut issues)?;
    Ok(VerifierReport {
        ok: issues.is_empty(),
        chains_checked: reports.len(),
        rows_checked,
        issues,
    })
}

/// EA-29 / EA-39: the control totals A2, A4, A6, A7 (PRINCIPLES_GAP_REPORT P11, proven on seeded data in
/// `tests_reconcile.rs`) and the ledger party links, checked on every run. Pure read.
fn control_totals(conn: &Connection, issues: &mut Vec<Issue>) -> Result<()> {
    // A2: each invoice header = the sum of its lines; each customer return = the sum of its lines (plus the invoice
    // rounding on the return that completes the invoice).
    collect(
        conn,
        "SELECT i.invoice_number, i.subtotal_paisa, i.discount_total_paisa, i.tax_total_paisa, l.g, l.d, l.t
         FROM sales_invoices i JOIN (SELECT invoice_id, SUM(mrp_per_ea_paisa * sold_ea) AS g, SUM(discount_paisa) AS d,
             SUM(tax_paisa) AS t FROM sales_items GROUP BY invoice_id) l ON l.invoice_id = i.id
         WHERE i.subtotal_paisa <> l.g OR i.discount_total_paisa <> l.d OR i.tax_total_paisa <> l.t ORDER BY i.id",
        "TOTALS",
        |r| {
            Ok(format!(
                "{}: header subtotal/discount/tax {}/{}/{} <> lines {}/{}/{}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?
            ))
        },
        issues,
    )?;
    collect(
        conn,
        // The return that completes an invoice also refunds the invoice rounding (custret.rs), never below 0.
        "SELECT r.return_number, r.refund_amount_paisa, l.amt FROM customer_returns r
         JOIN (SELECT return_id, SUM(refund_line_total_paisa) AS amt FROM customer_return_items GROUP BY return_id) l
           ON l.return_id = r.id
         JOIN sales_invoices i ON i.id = r.original_invoice_id
         WHERE r.refund_amount_paisa <> l.amt
           AND NOT (r.refund_amount_paisa = MAX(l.amt + i.rounding_diff_paisa, 0)
                    AND NOT EXISTS (SELECT 1 FROM sales_items s WHERE s.invoice_id = i.id AND s.returned_ea <> s.sold_ea))
         ORDER BY r.id",
        "TOTALS",
        |r| {
            Ok(format!(
                "{}: refund {} <> lines {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        },
        issues,
    )?;
    // A4: every invoice, GRN (opening stock included) and customer return has exactly its stock movements, per
    // (document, batch), in both directions (a missing movement and a movement with no document line both show).
    collect(
        conn,
        "WITH d(n, b, ea) AS MATERIALIZED (
             SELECT i.invoice_number, s.batch_id, -SUM(s.sold_ea) FROM sales_items s
               JOIN sales_invoices i ON i.id = s.invoice_id GROUP BY i.id, s.batch_id
             UNION ALL
             SELECT g.grn_number, b.id, CASE b.is_foc WHEN 1 THEN gi.received_foc_ea ELSE gi.received_ea END
               FROM stock_batches b JOIN grn_items gi ON gi.id = b.grn_item_id JOIN grns g ON g.id = gi.grn_id
             UNION ALL
             SELECT r.return_number, ri.batch_id, SUM(ri.returned_ea) FROM customer_return_items ri
               JOIN customer_returns r ON r.id = ri.return_id GROUP BY r.id, ri.batch_id),
         m(n, b, ea) AS MATERIALIZED (
             SELECT ref_number, batch_id, SUM(qty_ea) FROM stock_movements
              WHERE movement_type IN ('SALE_OUT', 'GRN_IN', 'OPENING_IN', 'CUSTOMER_RETURN_IN') GROUP BY ref_number, batch_id)
         SELECT d.n, d.b, d.ea, COALESCE(m.ea, 0) FROM d LEFT JOIN m ON m.n = d.n AND m.b = d.b WHERE d.ea <> COALESCE(m.ea, 0)
         UNION ALL
         SELECT m.n, m.b, 0, m.ea FROM m LEFT JOIN d ON d.n = m.n AND d.b = m.b WHERE d.n IS NULL",
        "MOVEMENTS",
        |r| {
            Ok(format!(
                "{} batch {}: document {} EA <> movements {} EA",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?
            ))
        },
        issues,
    )?;
    // A6: each closed shift keeps the expected totals recomputed now from its immutable rows.
    let closed: Vec<(i64, [i64; 4])> = {
        let mut st = conn.prepare(
            "SELECT id, expected_cash_paisa, expected_credit_paisa, expected_card_paisa, expected_bank_online_paisa
             FROM shifts WHERE status = 'CLOSED_LOCKED' ORDER BY id",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, stored) in closed {
        let e = crate::shift::expected_for(conn, id)?;
        let now = [e.cash_paisa, e.credit_paisa, e.card_paisa, e.bank_online_paisa];
        if stored != now {
            issues.push(issue(
                "SHIFT",
                format!("shift {id}: stored expected cash/credit/card/bank {stored:?} <> recomputed {now:?}"),
            ));
        }
    }
    // A7: each GRN total = its paid lines at cost = its supplier ledger credit (opening-stock imports post no ledger).
    collect(
        conn,
        "WITH gi AS MATERIALIZED (SELECT grn_id, SUM(received_ea * cost_per_ea_paisa) AS amt FROM grn_items GROUP BY grn_id),
              gl AS MATERIALIZED (SELECT ref_number, party_id, SUM(credit_paisa - debit_paisa) AS amt FROM party_ledger_entries
                                  WHERE party_type = 'SUPPLIER' AND ref_type = 'GRN' GROUP BY ref_number, party_id)
         SELECT g.grn_number, g.total_cost_paisa, COALESCE(gi.amt, 0) AS lines,
                CASE WHEN po.po_type = 'OPENING_IMPORT' THEN g.total_cost_paisa ELSE COALESCE(gl.amt, 0) END AS led
         FROM grns g LEFT JOIN purchase_orders po ON po.id = g.po_id LEFT JOIN gi ON gi.grn_id = g.id
              LEFT JOIN gl ON gl.ref_number = g.grn_number AND gl.party_id = g.supplier_id
         WHERE g.total_cost_paisa <> lines OR g.total_cost_paisa <> led ORDER BY g.id",
        "GRN",
        |r| {
            Ok(format!(
                "{}: total {} <> paid lines {} or supplier ledger {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?
            ))
        },
        issues,
    )?;
    // EA-39: a ledger row's party (no foreign key: CUSTOMER or SUPPLIER) must exist.
    collect(
        conn,
        "SELECT e.id, e.party_type, e.party_id, e.ref_number FROM party_ledger_entries e
         WHERE (e.party_type = 'CUSTOMER' AND NOT EXISTS (SELECT 1 FROM customers c WHERE c.id = e.party_id))
            OR (e.party_type = 'SUPPLIER' AND NOT EXISTS (SELECT 1 FROM suppliers s WHERE s.id = e.party_id)) ORDER BY e.id",
        "LINKS",
        |r| {
            Ok(format!(
                "ledger row {} ({}): {} {} does not exist",
                r.get::<_, i64>(0)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(1)?.to_lowercase(),
                r.get::<_, i64>(2)?
            ))
        },
        issues,
    )?;
    Ok(())
}

/// Everything the verifier needs to run without the application lock (R0, F-05): a read-only database handle and the
/// chain key. Built under the lock after the Owner check; `execute` runs off the lock; `record` writes the audit row.
pub struct VerifyJob {
    read: crate::db::ReadHandle,
    chain_secret: zeroize::Zeroizing<[u8; 32]>,
}

pub fn prepare(ctx: &CoreContext, u: &AuthUser) -> Result<VerifyJob> {
    perms::owner(u, "the verifier")?;
    Ok(VerifyJob {
        read: crate::db::ReadHandle::new(&ctx.paths.db_path(), &ctx.db_key),
        chain_secret: ctx.chain_master_secret()?,
    })
}

impl VerifyJob {
    /// Pure read on its own connection: the POS keeps posting while this scans the chains.
    pub fn execute(&self) -> Result<VerifierReport> {
        let conn = self.read.open()?;
        verify(&conn, &crate::chain::ChainKey::derive(&self.chain_secret))
    }

    /// EA-03: the TX01 "Verify hash chain" check (every chain of every counter), on the same read-only connection,
    /// so it runs without the application lock.
    pub fn chain_health(&self) -> Result<Vec<crate::chain::ChainReport>> {
        let conn = self.read.open()?;
        crate::chain::verify_all(&conn, &crate::chain::ChainKey::derive(&self.chain_secret))
    }
}

/// Writes the VERIFIER_OK / TAMPER_ALERT audit row (the Red Tamper Alert), under the application lock.
pub fn record(ctx: &CoreContext, u: &AuthUser, report: &VerifierReport, now: &str) -> Result<()> {
    let summary = if report.ok {
        format!("ok: {} chains, {} rows", report.chains_checked, report.rows_checked)
    } else {
        let first: Vec<String> = report.issues.iter().take(5).map(|i| format!("{} {}", i.kind, i.detail)).collect();
        format!("{} issue(s): {}", report.issues.len(), first.join("; "))
    };
    let event = if report.ok { "VERIFIER_OK" } else { "TAMPER_ALERT" };
    let detail: String = summary.chars().take(900).collect();
    crate::db::atomic(
        &ctx.conn,
        |_| false,
        || audit::log(&ctx.conn, &ctx.env, event, Some(u.id), "", &detail, now),
    )?;
    Ok(())
}

/// TV01 "Verify now" (Owner). A failure writes a `TAMPER_ALERT` audit row (the Red Tamper Alert).
/// One-call form for callers that already hold the lock (tests); the app shell uses prepare / execute / record.
pub fn run(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<VerifierReport> {
    perms::owner(u, "the verifier")?;
    let report = verify(&ctx.conn, &ctx.env.chain_key)?;
    record(ctx, u, &report, now)?;
    Ok(report)
}
