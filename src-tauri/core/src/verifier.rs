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
    /// CHAIN | PAYMENTS | STOCK | PARTY_BALANCE | NARCOTICS | RETURNS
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
    Ok(VerifierReport {
        ok: issues.is_empty(),
        chains_checked: reports.len(),
        rows_checked,
        issues,
    })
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
