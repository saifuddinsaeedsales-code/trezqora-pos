//! Owner Discount Matrix (Blueprint 4 TD01): ITEM > BRAND (manufacturer) > CATEGORY (dosage form), most specific
//! wins, no stacking. Only the Owner edits it, each edit needs the Owner PIN and is audit-logged.
use crate::audit::{self, Env};
use crate::auth;
use crate::drug::{require_primary, DOSAGE_FORMS};
use crate::ids::next_id;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscountInput {
    /// ITEM | BRAND | CATEGORY
    pub scope_type: String,
    #[serde(default)]
    pub medicine_id: Option<i64>,
    /// Manufacturer (BRAND) or dosage form (CATEGORY); empty for ITEM.
    #[serde(default)]
    pub target_value: String,
    pub discount_bp: i64,
    #[serde(default = "yes")]
    pub is_active: bool,
}
fn yes() -> bool {
    true
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscountRule {
    pub id: i64,
    pub scope_type: String,
    pub medicine_id: Option<i64>,
    pub target_value: String,
    pub discount_bp: i64,
    pub is_active: bool,
    pub entity_version: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppliedDiscount {
    pub rule_id: i64,
    pub scope_type: String,
    pub discount_bp: i64,
}

fn normalized(input: &DiscountInput) -> Result<DiscountInput> {
    if !(0..=10_000).contains(&input.discount_bp) {
        return Err(CoreError::Invalid("discount must be between 0% and 100%".into()));
    }
    let mut out = input.clone();
    match input.scope_type.as_str() {
        "ITEM" => {
            if input.medicine_id.is_none() {
                return Err(CoreError::Invalid("an item discount needs a medicine".into()));
            }
            out.target_value = String::new();
        }
        "BRAND" => {
            let t = input.target_value.split_whitespace().collect::<Vec<_>>().join(" ");
            if t.is_empty() {
                return Err(CoreError::Invalid("a brand discount needs a manufacturer name".into()));
            }
            out.medicine_id = None;
            out.target_value = t;
        }
        "CATEGORY" => {
            if !DOSAGE_FORMS.contains(&input.target_value.as_str()) {
                return Err(CoreError::Invalid("a category discount needs a dosage form".into()));
            }
            out.medicine_id = None;
        }
        _ => return Err(CoreError::Invalid("scope must be ITEM, BRAND or CATEGORY".into())),
    }
    Ok(out)
}

/// Saves (insert or update by scope) one rule. The Owner PIN is checked first, in its own step, so a wrong PIN
/// still counts toward lockout even though nothing is saved.
pub fn save_rule(conn: &Connection, env: &Env, owner_id: i64, owner_pin: &str, input: &DiscountInput, now: &str) -> Result<DiscountRule> {
    require_primary(conn, env)?;
    let input = normalized(input)?;
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(conn, now)?;
    auth::approve_with_owner_pin(conn, env, owner_id, owner_pin, "DISCOUNT_MATRIX_EDIT", &input.scope_type, now)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            if let Some(mid) = input.medicine_id {
                let ok: Option<i64> = conn
                    .query_row("SELECT 1 FROM medicines WHERE id = ?1", params![mid], |r| r.get(0))
                    .optional()?;
                if ok.is_none() {
                    return Err(CoreError::Invalid("medicine not found".into()));
                }
            }
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT id, discount_bp FROM discount_rules WHERE scope_type = ?1 AND COALESCE(medicine_id, 0) = ?2 AND target_value = ?3",
                    params![input.scope_type, input.medicine_id.unwrap_or(0), input.target_value],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (id, before) = match existing {
                Some((id, old_bp)) => {
                    conn.execute(
                        "UPDATE discount_rules SET discount_bp = ?1, is_active = ?2, updated_by = ?3, updated_at = ?4,
                            entity_version = entity_version + 1 WHERE id = ?5",
                        params![input.discount_bp, i64::from(input.is_active), owner_id, now, id],
                    )?;
                    (id, old_bp.to_string())
                }
                None => {
                    let id = next_id(conn, "discount_rules", env.counter_id)?;
                    conn.execute(
                        "INSERT INTO discount_rules(id, scope_type, medicine_id, target_value, discount_bp, is_active, updated_by, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            id,
                            input.scope_type,
                            input.medicine_id,
                            input.target_value,
                            input.discount_bp,
                            i64::from(input.is_active),
                            owner_id,
                            now
                        ],
                    )?;
                    (id, "none".to_string())
                }
            };
            audit::log(
                conn,
                env,
                "DISCOUNT_RULE_SAVED",
                Some(owner_id),
                &format!(
                    "{}:{}",
                    input.scope_type,
                    input.medicine_id.map_or(input.target_value.clone(), |m| m.to_string())
                ),
                &format!("bp {before} -> {} active {}", input.discount_bp, input.is_active),
                now,
            )?;
            get_rule(conn, id)
        },
    )
}

pub fn get_rule(conn: &Connection, id: i64) -> Result<DiscountRule> {
    conn.query_row(
        "SELECT id, scope_type, medicine_id, target_value, discount_bp, is_active, entity_version FROM discount_rules WHERE id = ?1",
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| CoreError::Invalid("discount rule not found".into()))
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DiscountRule> {
    Ok(DiscountRule {
        id: r.get(0)?,
        scope_type: r.get(1)?,
        medicine_id: r.get(2)?,
        target_value: r.get(3)?,
        discount_bp: r.get(4)?,
        is_active: r.get::<_, i64>(5)? == 1,
        entity_version: r.get(6)?,
    })
}

pub fn list_rules(conn: &Connection) -> Result<Vec<DiscountRule>> {
    let mut st = conn.prepare(
        "SELECT id, scope_type, medicine_id, target_value, discount_bp, is_active, entity_version FROM discount_rules
         ORDER BY CASE scope_type WHEN 'ITEM' THEN 1 WHEN 'BRAND' THEN 2 ELSE 3 END, target_value, medicine_id",
    )?;
    let rows = st.query_map([], row)?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// The single rule that applies to a medicine (ITEM > BRAND > CATEGORY; inactive rules are ignored; no stacking).
/// BRAND matches the manufacturer case-insensitively with collapsed spaces.
pub fn resolve(conn: &Connection, medicine_id: i64) -> Result<Option<AppliedDiscount>> {
    let (manufacturer, form): (String, String) = conn
        .query_row(
            "SELECT manufacturer, dosage_form FROM medicines WHERE id = ?1",
            params![medicine_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("medicine not found".into()))?;
    let maker = manufacturer.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let pick = |sql: &str, p: &dyn rusqlite::ToSql| -> Result<Option<AppliedDiscount>> {
        Ok(conn
            .query_row(sql, [p], |r| {
                Ok(AppliedDiscount {
                    rule_id: r.get(0)?,
                    scope_type: r.get(1)?,
                    discount_bp: r.get(2)?,
                })
            })
            .optional()?)
    };
    if let Some(d) = pick(
        "SELECT id, scope_type, discount_bp FROM discount_rules WHERE scope_type = 'ITEM' AND medicine_id = ?1 AND is_active = 1",
        &medicine_id,
    )? {
        return Ok(Some(d));
    }
    if !maker.is_empty() {
        if let Some(d) = pick(
            "SELECT id, scope_type, discount_bp FROM discount_rules WHERE scope_type = 'BRAND' AND lower(target_value) = ?1 AND is_active = 1",
            &maker,
        )? {
            return Ok(Some(d));
        }
    }
    pick(
        "SELECT id, scope_type, discount_bp FROM discount_rules WHERE scope_type = 'CATEGORY' AND target_value = ?1 AND is_active = 1",
        &form,
    )
}
