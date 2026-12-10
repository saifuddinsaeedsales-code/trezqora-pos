//! Supplier master (needed by TP01/TM01). Authored on the primary counter, Owner-only. `SYS-OPENING` is a
//! system supplier and is never listed for purchasing.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::drug::require_primary;
use crate::ids::{next_doc_number, next_id};
use crate::perms;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SupplierInput {
    pub name: String,
    #[serde(default)]
    pub whatsapp_phone: String,
    #[serde(default)]
    pub address: String,
    #[serde(default = "yes")]
    pub is_active: bool,
}
fn yes() -> bool {
    true
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Supplier {
    pub id: i64,
    pub supplier_code: String,
    pub name: String,
    pub whatsapp_phone: String,
    pub address: String,
    pub current_balance_paisa: i64,
    pub is_active: bool,
    pub entity_version: i64,
}

/// WhatsApp number in international digits: `0300-1234567` -> `923001234567`, `+92 300 1234567` -> `923001234567`.
/// Empty stays empty. Anything else that is not 10..=15 digits is refused.
pub fn normalize_phone(raw: &str) -> Result<String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Ok(String::new());
    }
    let intl = if let Some(rest) = digits.strip_prefix("00") {
        rest.to_string()
    } else if digits.len() == 11 && digits.starts_with("03") {
        format!("92{}", &digits[1..])
    } else {
        digits
    };
    if !(10..=15).contains(&intl.len()) {
        return Err(CoreError::Invalid(
            "WhatsApp number must be like 0300-1234567 or +92 300 1234567".into(),
        ));
    }
    Ok(intl)
}

fn clean(input: &SupplierInput) -> Result<SupplierInput> {
    let name = input.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > 120 {
        return Err(CoreError::Invalid("supplier name is required (up to 120 characters)".into()));
    }
    if input.address.chars().count() > 300 {
        return Err(CoreError::Invalid("address is longer than 300 characters".into()));
    }
    Ok(SupplierInput {
        name,
        whatsapp_phone: normalize_phone(&input.whatsapp_phone)?,
        address: input.address.trim().to_string(),
        is_active: input.is_active,
    })
}

fn name_taken(conn: &Connection, name: &str, except: i64) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM suppliers WHERE lower(name) = lower(?1) AND id <> ?2",
            params![name, except],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

pub fn create(ctx: &CoreContext, u: &AuthUser, input: &SupplierInput, now: &str) -> Result<Supplier> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Purchasing, "adding suppliers")?;
    let (conn, env) = (&ctx.conn, &ctx.env);
    require_primary(conn, env)?;
    let s = clean(input)?;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            if name_taken(conn, &s.name, 0)? {
                return Err(CoreError::Invalid(format!("a supplier named {} already exists", s.name)));
            }
            let id = next_id(conn, "suppliers", env.counter_id)?;
            let code = next_doc_number(conn, env.counter_id, &env.counter_code, "SUP")?;
            conn.execute(
                "INSERT INTO suppliers(id, supplier_code, name, whatsapp_phone, address, is_active, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, code, s.name, s.whatsapp_phone, s.address, i64::from(s.is_active), now],
            )?;
            audit::log(conn, env, "SUPPLIER_CREATED", Some(u.id), &code, &s.name, now)?;
            get(conn, id)
        },
    )
}

pub fn update(ctx: &CoreContext, u: &AuthUser, id: i64, expected_version: i64, input: &SupplierInput, now: &str) -> Result<Supplier> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Purchasing, "editing suppliers")?;
    let (conn, env) = (&ctx.conn, &ctx.env);
    require_primary(conn, env)?;
    let s = clean(input)?;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let cur = get(conn, id)?;
            if cur.supplier_code == "SYS-OPENING" {
                return Err(CoreError::Invalid("the system opening supplier cannot be edited".into()));
            }
            if cur.entity_version != expected_version {
                return Err(CoreError::Invalid(
                    "this supplier was changed by someone else; reload and try again".into(),
                ));
            }
            if name_taken(conn, &s.name, id)? {
                return Err(CoreError::Invalid(format!("a supplier named {} already exists", s.name)));
            }
            conn.execute(
                "UPDATE suppliers SET name = ?1, whatsapp_phone = ?2, address = ?3, is_active = ?4, entity_version = entity_version + 1 WHERE id = ?5",
                params![s.name, s.whatsapp_phone, s.address, i64::from(s.is_active), id],
            )?;
            let mut c = audit::Changes::new(expected_version);
            c.text("name", &cur.name, &s.name);
            c.text("whatsapp_phone", &cur.whatsapp_phone, &s.whatsapp_phone);
            c.text("address", &cur.address, &s.address);
            c.flag("is_active", cur.is_active, s.is_active);
            audit::log(conn, env, "SUPPLIER_UPDATED", Some(u.id), &cur.supplier_code, &c.details(), now)?;
            get(conn, id)
        },
    )
}

pub fn get(conn: &Connection, id: i64) -> Result<Supplier> {
    conn.query_row(
        "SELECT id, supplier_code, name, whatsapp_phone, address, current_balance_paisa, is_active, entity_version FROM suppliers WHERE id = ?1",
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| CoreError::Invalid("supplier not found".into()))
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Supplier> {
    Ok(Supplier {
        id: r.get(0)?,
        supplier_code: r.get(1)?,
        name: r.get(2)?,
        whatsapp_phone: r.get(3)?,
        address: r.get(4)?,
        current_balance_paisa: r.get(5)?,
        is_active: r.get::<_, i64>(6)? == 1,
        entity_version: r.get(7)?,
    })
}

/// Purchasing suppliers (system supplier excluded). Any signed-in user may list them (POs/GRNs need a picker);
/// balances are Owner-only and zeroed for others.
pub fn list(ctx: &CoreContext, u: &AuthUser, include_inactive: bool) -> Result<Vec<Supplier>> {
    let mut st = ctx.conn.prepare(
        "SELECT id, supplier_code, name, whatsapp_phone, address, current_balance_paisa, is_active, entity_version FROM suppliers
         WHERE supplier_code <> 'SYS-OPENING' AND is_active >= ?1 ORDER BY name",
    )?;
    let rows = st.query_map(params![if include_inactive { 0 } else { 1 }], row)?;
    let mut out = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    if !u.is_owner() {
        for s in &mut out {
            s.current_balance_paisa = 0;
        }
    }
    Ok(out)
}

/// Active purchasing supplier or an error.
pub fn require_active(conn: &Connection, id: i64) -> Result<Supplier> {
    let s = get(conn, id)?;
    if !s.is_active || s.supplier_code == "SYS-OPENING" {
        return Err(CoreError::Invalid("choose an active supplier".into()));
    }
    Ok(s)
}
