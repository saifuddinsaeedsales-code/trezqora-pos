//! Customer Credit customers for TS01 CREDIT payments (Blueprint 4 TS01-A01, 1.7). Customers may be created on any
//! counter by a cashier with `pos_sale`; only the Owner sets a credit limit (a new customer starts at 0, so credit
//! needs the Owner). Balance = SUM(debit - credit) of the customer's ledger rows, cached on `customers`.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::ids::{next_doc_number, next_id};
use crate::money;
use crate::suppliers::normalize_phone;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomerInput {
    pub name: String,
    pub phone: String,
    #[serde(default)]
    pub cnic: String,
    #[serde(default)]
    pub credit_limit_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Customer {
    pub id: i64,
    pub customer_code: String,
    pub name: String,
    pub phone: String,
    pub cnic: String,
    pub credit_limit_paisa: i64,
    pub current_balance_paisa: i64,
    pub is_active: bool,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Customer> {
    Ok(Customer {
        id: r.get(0)?,
        customer_code: r.get(1)?,
        name: r.get(2)?,
        phone: r.get(3)?,
        cnic: r.get(4)?,
        credit_limit_paisa: r.get(5)?,
        current_balance_paisa: r.get(6)?,
        is_active: r.get::<_, i64>(7)? == 1,
    })
}
const COLS: &str = "id, customer_code, name, phone, cnic, credit_limit_paisa, current_balance_paisa, is_active";

fn can_use(u: &AuthUser) -> Result<()> {
    if u.is_owner() || u.permissions.pos_sale || u.permissions.pos_return || u.permissions.tf_khata_recovery {
        Ok(())
    } else {
        Err(CoreError::Forbidden("needs the pos_sale permission".into()))
    }
}

pub fn get(conn: &Connection, id: i64) -> Result<Customer> {
    conn.query_row(&format!("SELECT {COLS} FROM customers WHERE id = ?1"), params![id], row)
        .optional()?
        .ok_or_else(|| CoreError::Invalid("customer not found".into()))
}

/// Search by name, phone or code (prefix/contains). Balances are hidden from cashiers without `tx_view_sales`.
pub fn search(ctx: &CoreContext, u: &AuthUser, text: &str) -> Result<Vec<Customer>> {
    can_use(u)?;
    let t = text.trim().to_lowercase();
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    let phone_like = normalize_phone(&t).unwrap_or(digits);
    let mut st = ctx.conn.prepare(&format!(
        "SELECT {COLS} FROM customers WHERE is_active = 1 AND (lower(name) LIKE ?1 OR lower(customer_code) LIKE ?1 OR (?2 <> '' AND phone LIKE ?3))
         ORDER BY name LIMIT 30"
    ))?;
    let rows = st.query_map(params![format!("%{t}%"), phone_like, format!("%{phone_like}%")], row)?;
    let mut out = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    if !(u.is_owner() || u.permissions.tx_view_sales) {
        for c in &mut out {
            c.current_balance_paisa = 0;
        }
    }
    Ok(out)
}

pub fn create(ctx: &CoreContext, u: &AuthUser, input: &CustomerInput, now: &str) -> Result<Customer> {
    can_use(u)?;
    ctx.ensure_module(crate::entitlement::Module::Finance)?;
    ctx.ensure_posting_allowed()?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(CoreError::Invalid("customer name is required (max 100 characters)".into()));
    }
    let phone = normalize_phone(&input.phone)?;
    if phone.is_empty() {
        return Err(CoreError::Invalid("customer phone is required".into()));
    }
    if !(0..=money::MAX_PAISA).contains(&input.credit_limit_paisa) {
        return Err(CoreError::Invalid("credit limit must be 0 or more".into()));
    }
    if input.credit_limit_paisa > 0 && !u.is_owner() {
        return Err(CoreError::Forbidden("only the Owner sets a credit limit".into()));
    }
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            if conn
                .query_row("SELECT 1 FROM customers WHERE phone = ?1", params![phone], |r| r.get::<_, i64>(0))
                .optional()?
                .is_some()
            {
                return Err(CoreError::Invalid("a customer with this phone already exists".into()));
            }
            let id = next_id(conn, "customers", ctx.env.counter_id)?;
            let code = next_doc_number(conn, ctx.env.counter_id, &ctx.env.counter_code, "CUST")?;
            conn.execute(
            "INSERT INTO customers(id, customer_code, name, phone, cnic, credit_limit_paisa, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, code, name, phone, input.cnic.trim(), input.credit_limit_paisa, now],
        )?;
            audit::log(
                conn,
                &ctx.env,
                "CUSTOMER_CREATED",
                Some(u.id),
                &code,
                &format!("limit {}", input.credit_limit_paisa),
                now,
            )?;
            get(conn, id)
        },
    )
}

/// Owner changes a credit limit (audit-logged).
pub fn set_credit_limit(ctx: &CoreContext, u: &AuthUser, id: i64, limit_paisa: i64, now: &str) -> Result<Customer> {
    crate::perms::owner_write_in(ctx, u, crate::entitlement::Module::Finance, "credit limits")?;
    if !(0..=money::MAX_PAISA).contains(&limit_paisa) {
        return Err(CoreError::Invalid("credit limit must be 0 or more".into()));
    }
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let c = get(conn, id)?;
            conn.execute(
                "UPDATE customers SET credit_limit_paisa = ?1, entity_version = entity_version + 1 WHERE id = ?2",
                params![limit_paisa, id],
            )?;
            audit::log(
                conn,
                &ctx.env,
                "CREDIT_LIMIT_SET",
                Some(u.id),
                &c.customer_code,
                &format!("{} -> {limit_paisa}", c.credit_limit_paisa),
                now,
            )?;
            get(conn, id)
        },
    )
}

/// Balance recomputed from the ledger (the Verifier compares it with the cache).
pub fn balance_from_ledger(conn: &Connection, id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(debit_paisa - credit_paisa), 0) FROM party_ledger_entries WHERE party_type = 'CUSTOMER' AND party_id = ?1",
        params![id],
        |r| r.get(0),
    )?)
}
