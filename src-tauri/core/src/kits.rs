//! Quick-Kits (`KIT-XXXX`) and salt-interaction pairs (Blueprint 4 TD01). Kits expand into individual lines;
//! FEFO verification of those lines happens at the POS (Stage 4). Salt advisories never block a sale.
use crate::audit::{self, Env};
use crate::drug::require_primary;
use crate::ids::{next_doc_number, next_id};
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KitItem {
    pub medicine_id: i64,
    pub qty_ea: i64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct KitInput {
    #[serde(default)]
    pub id: Option<i64>,
    pub kit_name: String,
    pub items: Vec<KitItem>,
    #[serde(default = "yes")]
    pub is_active: bool,
}
fn yes() -> bool {
    true
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Kit {
    pub id: i64,
    pub kit_code: String,
    pub kit_name: String,
    pub is_active: bool,
    pub items: Vec<KitItem>,
}

pub fn save_kit(conn: &Connection, env: &Env, user_id: i64, input: &KitInput, now: &str) -> Result<Kit> {
    require_primary(conn, env)?;
    let name = input.kit_name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > 120 {
        return Err(CoreError::Invalid("kit name is required (up to 120 characters)".into()));
    }
    if input.items.is_empty() {
        return Err(CoreError::Invalid("a kit needs at least one medicine".into()));
    }
    let mut seen = BTreeSet::new();
    for it in &input.items {
        if it.qty_ea < 1 || it.qty_ea > 100_000 {
            return Err(CoreError::Invalid("kit quantities must be between 1 and 100000 EA".into()));
        }
        if !seen.insert(it.medicine_id) {
            return Err(CoreError::Invalid("a medicine appears twice in the kit".into()));
        }
    }
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            for it in &input.items {
                let ok: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM medicines WHERE id = ?1 AND is_active = 1",
                        params![it.medicine_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if ok.is_none() {
                    return Err(CoreError::Invalid("a kit medicine is missing or inactive".into()));
                }
            }
            let (id, code, event) = match input.id {
                Some(id) => {
                    let code: String = conn
                        .query_row("SELECT kit_code FROM prescription_kits WHERE id = ?1", params![id], |r| r.get(0))
                        .optional()?
                        .ok_or_else(|| CoreError::Invalid("kit not found".into()))?;
                    conn.execute(
                        "UPDATE prescription_kits SET kit_name = ?1, is_active = ?2 WHERE id = ?3",
                        params![name, i64::from(input.is_active), id],
                    )?;
                    conn.execute("DELETE FROM prescription_kit_items WHERE kit_id = ?1", params![id])?;
                    (id, code, "KIT_UPDATED")
                }
                None => {
                    let id = next_id(conn, "prescription_kits", env.counter_id)?;
                    let code = next_doc_number(conn, env.counter_id, &env.counter_code, "KIT")?;
                    conn.execute(
                        "INSERT INTO prescription_kits(id, kit_code, kit_name, is_active) VALUES (?1, ?2, ?3, ?4)",
                        params![id, code, name, i64::from(input.is_active)],
                    )?;
                    (id, code, "KIT_CREATED")
                }
            };
            for it in &input.items {
                let iid = next_id(conn, "prescription_kit_items", env.counter_id)?;
                conn.execute(
                    "INSERT INTO prescription_kit_items(id, kit_id, medicine_id, qty_ea) VALUES (?1, ?2, ?3, ?4)",
                    params![iid, id, it.medicine_id, it.qty_ea],
                )?;
            }
            audit::log(conn, env, event, Some(user_id), &code, &format!("{} items", input.items.len()), now)?;
            get_kit(conn, id)
        },
    )
}

pub fn get_kit(conn: &Connection, id: i64) -> Result<Kit> {
    let (kit_code, kit_name, active): (String, String, i64) = conn
        .query_row(
            "SELECT kit_code, kit_name, is_active FROM prescription_kits WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("kit not found".into()))?;
    let mut st = conn.prepare("SELECT medicine_id, qty_ea FROM prescription_kit_items WHERE kit_id = ?1 ORDER BY id")?;
    let items = st
        .query_map(params![id], |r| {
            Ok(KitItem {
                medicine_id: r.get(0)?,
                qty_ea: r.get(1)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Kit {
        id,
        kit_code,
        kit_name,
        is_active: active == 1,
        items,
    })
}

pub fn list_kits(conn: &Connection) -> Result<Vec<Kit>> {
    let ids: Vec<i64> = {
        let mut st = conn.prepare("SELECT id FROM prescription_kits ORDER BY kit_code")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    ids.into_iter().map(|id| get_kit(conn, id)).collect()
}

/// Kit code (`KIT-0001`) -> its lines, for the POS to expand. Inactive kits do not expand.
pub fn expand_kit(conn: &Connection, kit_code: &str) -> Result<Vec<KitItem>> {
    let id: i64 = conn
        .query_row(
            "SELECT id FROM prescription_kits WHERE kit_code = ?1 AND is_active = 1",
            params![kit_code.trim().to_ascii_uppercase()],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid(format!("kit {kit_code} not found")))?;
    Ok(get_kit(conn, id)?.items)
}

// ------------------------------------------------------------------ salt interaction pairs

/// Lowercase, collapsed-space salt name.
pub fn salt_key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Salt tokens of a generic formula: split on `+ , ; / &`, each lowercased and space-collapsed.
pub fn formula_salts(formula: &str) -> BTreeSet<String> {
    formula
        .split(['+', ',', ';', '/', '&'])
        .map(salt_key)
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaltPair {
    #[serde(default)]
    pub id: i64,
    pub salt_a: String,
    pub salt_b: String,
    pub severity: String,
    pub warning_note: String,
}

/// Stores a pair as lowercase with `salt_a < salt_b` (input order does not matter). Re-saving updates the note.
pub fn save_salt_pair(conn: &Connection, env: &Env, user_id: i64, input: &SaltPair, now: &str) -> Result<SaltPair> {
    require_primary(conn, env)?;
    let (a, b) = (salt_key(&input.salt_a), salt_key(&input.salt_b));
    if a.is_empty() || b.is_empty() || a == b {
        return Err(CoreError::Invalid("enter two different salt names".into()));
    }
    if !["MODERATE", "SEVERE"].contains(&input.severity.as_str()) {
        return Err(CoreError::Invalid("severity must be MODERATE or SEVERE".into()));
    }
    let note = input.warning_note.trim();
    if note.is_empty() || note.chars().count() > 500 {
        return Err(CoreError::Invalid("a warning note is required (up to 500 characters)".into()));
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT id FROM salt_interactions WHERE salt_a = ?1 AND salt_b = ?2",
                    params![a, b],
                    |r| r.get(0),
                )
                .optional()?;
            let id = match existing {
                Some(id) => {
                    conn.execute(
                        "UPDATE salt_interactions SET severity = ?1, warning_note = ?2 WHERE id = ?3",
                        params![input.severity, note, id],
                    )?;
                    id
                }
                None => {
                    let id = next_id(conn, "salt_interactions", env.counter_id)?;
                    conn.execute(
                        "INSERT INTO salt_interactions(id, salt_a, salt_b, severity, warning_note) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![id, a, b, input.severity, note],
                    )?;
                    id
                }
            };
            audit::log(
                conn,
                env,
                "SALT_PAIR_SAVED",
                Some(user_id),
                &format!("{a} + {b}"),
                &input.severity,
                now,
            )?;
            Ok(SaltPair {
                id,
                salt_a: a.clone(),
                salt_b: b.clone(),
                severity: input.severity.clone(),
                warning_note: note.to_string(),
            })
        },
    )
}

pub fn remove_salt_pair(conn: &Connection, env: &Env, user_id: i64, id: i64, now: &str) -> Result<()> {
    require_primary(conn, env)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let (a, b): (String, String) = conn
                .query_row("SELECT salt_a, salt_b FROM salt_interactions WHERE id = ?1", params![id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?
                .ok_or_else(|| CoreError::Invalid("salt pair not found".into()))?;
            conn.execute("DELETE FROM salt_interactions WHERE id = ?1", params![id])?;
            audit::log(conn, env, "SALT_PAIR_REMOVED", Some(user_id), &format!("{a} + {b}"), "", now)?;
            Ok(())
        },
    )
}

pub fn list_salt_pairs(conn: &Connection) -> Result<Vec<SaltPair>> {
    let mut st = conn.prepare("SELECT id, salt_a, salt_b, severity, warning_note FROM salt_interactions ORDER BY salt_a, salt_b")?;
    let rows = st.query_map([], |r| {
        Ok(SaltPair {
            id: r.get(0)?,
            salt_a: r.get(1)?,
            salt_b: r.get(2)?,
            severity: r.get(3)?,
            warning_note: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Advisories for a set of medicines (e.g. a bill): pairs whose salts come from two DIFFERENT medicines.
/// A fixed-dose combination containing both salts is not flagged against itself.
pub fn salt_advisories(conn: &Connection, medicine_ids: &[i64]) -> Result<Vec<SaltPair>> {
    let mut by_salt: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for id in medicine_ids {
        let f: Option<String> = conn
            .query_row("SELECT generic_formula FROM medicines WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        for s in formula_salts(&f.unwrap_or_default()) {
            by_salt.entry(s).or_default().insert(*id);
        }
    }
    Ok(list_salt_pairs(conn)?
        .into_iter()
        .filter(|p| match (by_salt.get(&p.salt_a), by_salt.get(&p.salt_b)) {
            (Some(x), Some(y)) => x.iter().any(|m| y.iter().any(|n| n != m)),
            _ => false,
        })
        .collect())
}
