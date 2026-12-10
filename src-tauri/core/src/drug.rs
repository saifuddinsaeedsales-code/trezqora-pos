//! TD01 Drug Master (Blueprint 4): MED codes, normalized duplicate block, EA packing, forms/storage, barcodes,
//! FTS5 prefix search. Master data is authored on the primary counter only (Blueprint 1.7).
use crate::audit::{self, Env};
use crate::ids::{next_doc_number, next_id};
use crate::units::{barcode_multiplier, Pack, MAX_ML_PER_BOTTLE};
use crate::{CoreError, Result};
use icu_normalizer::ComposingNormalizerBorrowed;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DOSAGE_FORMS: &[&str] = &[
    "TABLET",
    "CAPSULE",
    "SYRUP",
    "INJECTION_VIAL",
    "INJECTION_AMP",
    "DRIP_IV",
    "DROPS",
    "CREAM_GEL",
    "INHALER",
    "SURGICAL",
    "GENERAL",
];
pub const STORAGE_TEMPS: &[&str] = &["ROOM_15_25C", "COOL_8_15C", "FRIDGE_2_8C", "FREEZER_MINUS_20C"];
pub const BARCODE_LABELS: &[&str] = &["UNIT", "STRIP", "BOX"];
/// Forms that are sold by volume and must declare `ml_per_bottle > 0`.
pub const LIQUID_FORMS: &[&str] = &["SYRUP", "DROPS"];
const MAX_TEXT: usize = 200;

/// `normalize` = Unicode NFKC, lowercase, strip punctuation except `. % /`, collapse whitespace, trim.
pub fn normalize(s: &str) -> String {
    let nfkc = ComposingNormalizerBorrowed::new_nfkc().normalize(s);
    let lower = nfkc.to_lowercase();
    let kept: String = lower
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '.' | '%' | '/'))
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MedicineInput {
    pub brand_name: String,
    pub generic_formula: String,
    #[serde(default)]
    pub strength: String,
    #[serde(default)]
    pub manufacturer: String,
    pub dosage_form: String,
    #[serde(default = "default_storage")]
    pub storage_temp: String,
    #[serde(default = "default_pack_label")]
    pub pack_label: String,
    pub strips_per_box: i64,
    pub ea_per_strip: i64,
    #[serde(default)]
    pub ml_per_bottle: i64,
    #[serde(default)]
    pub rack_location: String,
    #[serde(default)]
    pub default_supplier_id: Option<i64>,
    #[serde(default = "default_min_stock")]
    pub min_stock_ea: i64,
    #[serde(default)]
    pub tax_bp: i64,
    #[serde(default)]
    pub is_controlled_drug: bool,
}
fn default_storage() -> String {
    "ROOM_15_25C".into()
}
fn default_pack_label() -> String {
    "1x10".into()
}
fn default_min_stock() -> i64 {
    20
}

impl MedicineInput {
    pub fn pack(&self) -> Result<Pack> {
        Pack::new(self.strips_per_box, self.ea_per_strip)
    }

    /// `normalize(brand)|normalize(formula)|normalize(strength)|dosage_form|normalize(pack_label)|strips_per_box|ea_per_strip`
    pub fn dedup_signature(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            normalize(&self.brand_name),
            normalize(&self.generic_formula),
            normalize(&self.strength),
            self.dosage_form,
            normalize(&self.pack_label),
            self.strips_per_box,
            self.ea_per_strip
        )
    }

    /// Field rules shared by the form and the importer. Returns every problem, not just the first.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.brand_name.trim().is_empty() {
            p.push("brand name is required".to_string());
        }
        if self.generic_formula.trim().is_empty() {
            p.push("generic formula is required".to_string());
        }
        for (name, v) in [
            ("brand name", &self.brand_name),
            ("generic formula", &self.generic_formula),
            ("strength", &self.strength),
            ("manufacturer", &self.manufacturer),
            ("pack label", &self.pack_label),
            ("rack location", &self.rack_location),
        ] {
            if v.chars().count() > MAX_TEXT {
                p.push(format!("{name} is longer than {MAX_TEXT} characters"));
            }
        }
        if !DOSAGE_FORMS.contains(&self.dosage_form.as_str()) {
            p.push(format!("dosage form must be one of {}", DOSAGE_FORMS.join(", ")));
        }
        if !STORAGE_TEMPS.contains(&self.storage_temp.as_str()) {
            p.push(format!("storage temperature must be one of {}", STORAGE_TEMPS.join(", ")));
        }
        if self.pack_label.trim().is_empty() {
            p.push("pack label is required (e.g. 1x10)".to_string());
        }
        if let Err(e) = self.pack() {
            p.push(e.to_string());
        }
        if self.ml_per_bottle < 0 || self.ml_per_bottle > MAX_ML_PER_BOTTLE {
            p.push(format!("ml per bottle must be between 0 and {MAX_ML_PER_BOTTLE}"));
        }
        if LIQUID_FORMS.contains(&self.dosage_form.as_str()) && self.ml_per_bottle <= 0 {
            p.push(format!("{} requires ml per bottle greater than 0", self.dosage_form));
        }
        if self.min_stock_ea < 0 {
            p.push("minimum stock cannot be negative".to_string());
        }
        if !(0..=10_000).contains(&self.tax_bp) {
            p.push("tax must be between 0% and 100%".to_string());
        }
        p
    }

    pub fn validate(&self) -> Result<()> {
        let p = self.problems();
        if p.is_empty() {
            Ok(())
        } else {
            Err(CoreError::Invalid(p.join("; ")))
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Barcode {
    pub id: i64,
    pub barcode: String,
    pub label: String,
    pub pack_multiplier_ea: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Medicine {
    pub id: i64,
    pub product_code: String,
    #[serde(flatten)]
    pub input: MedicineInput,
    pub ea_per_box: i64,
    pub dedup_signature: String,
    pub entity_version: i64,
    pub is_active: bool,
    pub barcodes: Vec<Barcode>,
}

/// Master data is authored on the primary counter only.
pub fn require_primary(conn: &Connection, env: &Env) -> Result<()> {
    let primary: Option<i64> = conn
        .query_row("SELECT is_primary FROM counters WHERE id = ?1", params![env.counter_id], |r| {
            r.get(0)
        })
        .optional()?;
    if primary == Some(1) {
        Ok(())
    } else {
        Err(CoreError::Invalid(
            "master data can only be changed on the primary counter (C1)".into(),
        ))
    }
}

fn check_supplier(conn: &Connection, id: Option<i64>) -> Result<()> {
    if let Some(id) = id {
        let ok: Option<i64> = conn
            .query_row("SELECT 1 FROM suppliers WHERE id = ?1 AND is_active = 1", params![id], |r| r.get(0))
            .optional()?;
        if ok.is_none() {
            return Err(CoreError::Invalid("default supplier does not exist".into()));
        }
    }
    Ok(())
}

/// Existing product code with this signature (excluding `except_id`), if any.
pub fn find_duplicate(conn: &Connection, signature: &str, except_id: Option<i64>) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT product_code FROM medicines WHERE dedup_signature = ?1 AND id <> ?2",
            params![signature, except_id.unwrap_or(0)],
            |r| r.get(0),
        )
        .optional()?)
}

fn insert_row(conn: &Connection, env: &Env, input: &MedicineInput, now: &str) -> Result<(i64, String)> {
    let sig = input.dedup_signature();
    if let Some(code) = find_duplicate(conn, &sig, None)? {
        return Err(CoreError::Duplicate { existing_code: code });
    }
    let id = next_id(conn, "medicines", env.counter_id)?;
    let code = next_doc_number(conn, env.counter_id, &env.counter_code, "MED")?;
    conn.execute(
        "INSERT INTO medicines(id, product_code, brand_name, generic_formula, strength, manufacturer, dosage_form, storage_temp,
            pack_label, dedup_signature, strips_per_box, ea_per_strip, ml_per_bottle, rack_location, default_supplier_id,
            min_stock_ea, tax_bp, is_controlled_drug, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            id,
            code,
            input.brand_name.trim(),
            input.generic_formula.trim(),
            input.strength.trim(),
            input.manufacturer.trim(),
            input.dosage_form,
            input.storage_temp,
            input.pack_label.trim(),
            sig,
            input.strips_per_box,
            input.ea_per_strip,
            input.ml_per_bottle,
            input.rack_location.trim(),
            input.default_supplier_id,
            input.min_stock_ea,
            input.tax_bp,
            i64::from(input.is_controlled_drug),
            now
        ],
    )?;
    Ok((id, code))
}

/// Creates a medicine inside the caller's transaction (used by the form and the importer). No audit row.
pub fn insert_medicine(conn: &Connection, env: &Env, input: &MedicineInput, now: &str) -> Result<(i64, String)> {
    input.validate()?;
    check_supplier(conn, input.default_supplier_id)?;
    insert_row(conn, env, input, now)
}

/// TD01 form: creates a medicine (`MED-XXXX`) with optional unit barcodes, atomically and audit-logged.
pub fn create_medicine(
    conn: &Connection,
    env: &Env,
    user_id: i64,
    input: &MedicineInput,
    barcodes: &[(String, String)],
    now: &str,
) -> Result<Medicine> {
    require_primary(conn, env)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let (id, code) = insert_medicine(conn, env, input, now)?;
            for (bc, label) in barcodes {
                insert_barcode(conn, env, id, bc, label)?;
            }
            audit::log(conn, env, "MEDICINE_CREATED", Some(user_id), &code, input.brand_name.trim(), now)?;
            get_medicine(conn, id)
        },
    )
}

/// TD01 edit with optimistic concurrency (`expected_version`). Recomputes the signature and STRIP/BOX barcode multipliers.
pub fn update_medicine(
    conn: &Connection,
    env: &Env,
    user_id: i64,
    id: i64,
    expected_version: i64,
    input: &MedicineInput,
    now: &str,
) -> Result<Medicine> {
    require_primary(conn, env)?;
    input.validate()?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let current = get_medicine(conn, id)?;
            if current.entity_version != expected_version {
                return Err(CoreError::Invalid(
                    "this medicine was changed by someone else; reload and try again".into(),
                ));
            }
            check_supplier(conn, input.default_supplier_id)?;
            let sig = input.dedup_signature();
            if let Some(code) = find_duplicate(conn, &sig, Some(id))? {
                return Err(CoreError::Duplicate { existing_code: code });
            }
            conn.execute(
                "UPDATE medicines SET brand_name = ?1, generic_formula = ?2, strength = ?3, manufacturer = ?4, dosage_form = ?5,
                    storage_temp = ?6, pack_label = ?7, dedup_signature = ?8, strips_per_box = ?9, ea_per_strip = ?10,
                    ml_per_bottle = ?11, rack_location = ?12, default_supplier_id = ?13, min_stock_ea = ?14, tax_bp = ?15,
                    is_controlled_drug = ?16, entity_version = entity_version + 1
                 WHERE id = ?17",
                params![
                    input.brand_name.trim(),
                    input.generic_formula.trim(),
                    input.strength.trim(),
                    input.manufacturer.trim(),
                    input.dosage_form,
                    input.storage_temp,
                    input.pack_label.trim(),
                    sig,
                    input.strips_per_box,
                    input.ea_per_strip,
                    input.ml_per_bottle,
                    input.rack_location.trim(),
                    input.default_supplier_id,
                    input.min_stock_ea,
                    input.tax_bp,
                    i64::from(input.is_controlled_drug),
                    id
                ],
            )?;
            let pack = input.pack()?;
            for b in &current.barcodes {
                let m = barcode_multiplier(&b.label, pack)?;
                if m != b.pack_multiplier_ea {
                    conn.execute(
                        "UPDATE medicine_barcodes SET pack_multiplier_ea = ?1 WHERE id = ?2",
                        params![m, b.id],
                    )?;
                }
            }
            audit::log(
                conn,
                env,
                "MEDICINE_UPDATED",
                Some(user_id),
                &current.product_code,
                &medicine_changes(&current.input, input, expected_version),
                now,
            )?;
            get_medicine(conn, id)
        },
    )
}

/// M4: "version N -> N+1" plus every column `update_medicine` writes (except `dedup_signature`, which is derived)
/// whose stored value differs from the value written. `new` is compared exactly as it is written (trimmed text).
fn medicine_changes(old: &MedicineInput, new: &MedicineInput, version: i64) -> String {
    let mut c = audit::Changes::new(version);
    c.text("brand_name", &old.brand_name, new.brand_name.trim());
    c.text("generic_formula", &old.generic_formula, new.generic_formula.trim());
    c.text("strength", &old.strength, new.strength.trim());
    c.text("manufacturer", &old.manufacturer, new.manufacturer.trim());
    c.text("dosage_form", &old.dosage_form, &new.dosage_form);
    c.text("storage_temp", &old.storage_temp, &new.storage_temp);
    c.text("pack_label", &old.pack_label, new.pack_label.trim());
    c.int("strips_per_box", old.strips_per_box, new.strips_per_box);
    c.int("ea_per_strip", old.ea_per_strip, new.ea_per_strip);
    c.int("ml_per_bottle", old.ml_per_bottle, new.ml_per_bottle);
    c.text("rack_location", &old.rack_location, new.rack_location.trim());
    c.opt_id("default_supplier_id", old.default_supplier_id, new.default_supplier_id);
    c.int("min_stock_ea", old.min_stock_ea, new.min_stock_ea);
    c.int("tax_bp", old.tax_bp, new.tax_bp);
    c.flag("is_controlled_drug", old.is_controlled_drug, new.is_controlled_drug);
    c.details()
}

/// Deactivates/reactivates (medicines are never deleted: posted records reference them).
pub fn set_medicine_active(conn: &Connection, env: &Env, user_id: i64, id: i64, active: bool, now: &str) -> Result<Medicine> {
    require_primary(conn, env)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let m = get_medicine(conn, id)?;
            conn.execute(
                "UPDATE medicines SET is_active = ?1, entity_version = entity_version + 1 WHERE id = ?2",
                params![i64::from(active), id],
            )?;
            let ev = if active { "MEDICINE_ACTIVATED" } else { "MEDICINE_DEACTIVATED" };
            audit::log(conn, env, ev, Some(user_id), &m.product_code, "", now)?;
            get_medicine(conn, id)
        },
    )
}

/// Barcode text: 4..=64 ASCII letters/digits (1D/EAN/GS1 data without separators).
pub fn clean_barcode(raw: &str) -> Result<String> {
    let b = raw.trim();
    if !(4..=64).contains(&b.len()) || !b.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(CoreError::Invalid(format!("barcode \"{raw}\" must be 4 to 64 letters or digits")));
    }
    Ok(b.to_string())
}

pub fn barcode_owner(conn: &Connection, barcode: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT m.product_code FROM medicine_barcodes b JOIN medicines m ON m.id = b.medicine_id WHERE b.barcode = ?1",
            params![barcode],
            |r| r.get(0),
        )
        .optional()?)
}

/// Adds a barcode inside the caller's transaction; the EA multiplier comes from the label and the pack.
pub fn insert_barcode(conn: &Connection, env: &Env, medicine_id: i64, raw: &str, label: &str) -> Result<i64> {
    let bc = clean_barcode(raw)?;
    let (spb, eps): (i64, i64) = conn
        .query_row(
            "SELECT strips_per_box, ea_per_strip FROM medicines WHERE id = ?1",
            params![medicine_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("medicine not found".into()))?;
    let mult = barcode_multiplier(label, Pack::new(spb, eps)?)?;
    if let Some(code) = barcode_owner(conn, &bc)? {
        return Err(CoreError::Invalid(format!("barcode {bc} is already used by {code}")));
    }
    let id = next_id(conn, "medicine_barcodes", env.counter_id)?;
    conn.execute(
        "INSERT INTO medicine_barcodes(id, medicine_id, barcode, pack_multiplier_ea, label) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, medicine_id, bc, mult, label],
    )?;
    Ok(id)
}

pub fn add_barcode(conn: &Connection, env: &Env, user_id: i64, medicine_id: i64, raw: &str, label: &str, now: &str) -> Result<Medicine> {
    require_primary(conn, env)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            insert_barcode(conn, env, medicine_id, raw, label)?;
            conn.execute(
                "UPDATE medicines SET entity_version = entity_version + 1 WHERE id = ?1",
                params![medicine_id],
            )?;
            let m = get_medicine(conn, medicine_id)?;
            audit::log(
                conn,
                env,
                "BARCODE_ADDED",
                Some(user_id),
                &m.product_code,
                &format!("{} {}", raw.trim(), label),
                now,
            )?;
            Ok(m)
        },
    )
}

pub fn remove_barcode(conn: &Connection, env: &Env, user_id: i64, barcode_id: i64, now: &str) -> Result<Medicine> {
    require_primary(conn, env)?;
    crate::db::posting(
        conn,
        env,
        now,
        |_| false,
        || {
            let (mid, bc): (i64, String) = conn
                .query_row(
                    "SELECT medicine_id, barcode FROM medicine_barcodes WHERE id = ?1",
                    params![barcode_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| CoreError::Invalid("barcode not found".into()))?;
            conn.execute("DELETE FROM medicine_barcodes WHERE id = ?1", params![barcode_id])?;
            conn.execute(
                "UPDATE medicines SET entity_version = entity_version + 1 WHERE id = ?1",
                params![mid],
            )?;
            let m = get_medicine(conn, mid)?;
            audit::log(conn, env, "BARCODE_REMOVED", Some(user_id), &m.product_code, &bc, now)?;
            Ok(m)
        },
    )
}

pub fn get_medicine(conn: &Connection, id: i64) -> Result<Medicine> {
    let mut m = conn
        .query_row(
            "SELECT id, product_code, brand_name, generic_formula, strength, manufacturer, dosage_form, storage_temp, pack_label,
                    strips_per_box, ea_per_strip, ml_per_bottle, rack_location, default_supplier_id, min_stock_ea, tax_bp,
                    is_controlled_drug, ea_per_box, dedup_signature, entity_version, is_active
             FROM medicines WHERE id = ?1",
            params![id],
            |r| {
                Ok(Medicine {
                    id: r.get(0)?,
                    product_code: r.get(1)?,
                    input: MedicineInput {
                        brand_name: r.get(2)?,
                        generic_formula: r.get(3)?,
                        strength: r.get(4)?,
                        manufacturer: r.get(5)?,
                        dosage_form: r.get(6)?,
                        storage_temp: r.get(7)?,
                        pack_label: r.get(8)?,
                        strips_per_box: r.get(9)?,
                        ea_per_strip: r.get(10)?,
                        ml_per_bottle: r.get(11)?,
                        rack_location: r.get(12)?,
                        default_supplier_id: r.get(13)?,
                        min_stock_ea: r.get(14)?,
                        tax_bp: r.get(15)?,
                        is_controlled_drug: r.get::<_, i64>(16)? == 1,
                    },
                    ea_per_box: r.get(17)?,
                    dedup_signature: r.get(18)?,
                    entity_version: r.get(19)?,
                    is_active: r.get::<_, i64>(20)? == 1,
                    barcodes: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("medicine not found".into()))?;
    let mut st = conn.prepare("SELECT id, barcode, label, pack_multiplier_ea FROM medicine_barcodes WHERE medicine_id = ?1 ORDER BY id")?;
    let rows = st.query_map(params![id], |r| {
        Ok(Barcode {
            id: r.get(0)?,
            barcode: r.get(1)?,
            label: r.get(2)?,
            pack_multiplier_ea: r.get(3)?,
        })
    })?;
    m.barcodes = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(m)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MedicineHit {
    pub id: i64,
    pub product_code: String,
    pub brand_name: String,
    pub generic_formula: String,
    pub strength: String,
    pub manufacturer: String,
    pub dosage_form: String,
    pub pack_label: String,
    pub rack_location: String,
    pub is_controlled_drug: bool,
    pub is_active: bool,
}

/// Turns free text into an FTS5 prefix query: every word must match the start of a word in any indexed column.
/// Only letters/digits survive, so user text can never inject FTS5 syntax. `None` when nothing searchable remains.
pub fn fts_prefix_query(text: &str) -> Option<String> {
    let norm = ComposingNormalizerBorrowed::new_nfkc().normalize(text).to_lowercase();
    let terms: Vec<String> = norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(8)
        .map(|t| format!("\"{t}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// TD01/TS01 search: exact barcode first, then FTS5 prefix matches ranked by bm25.
pub fn search_medicines(conn: &Connection, text: &str, limit: i64, include_inactive: bool) -> Result<Vec<MedicineHit>> {
    let limit = limit.clamp(1, 200);
    let cols = "m.id, m.product_code, m.brand_name, m.generic_formula, m.strength, m.manufacturer, m.dosage_form, m.pack_label,
                m.rack_location, m.is_controlled_drug, m.is_active";
    let map = |r: &rusqlite::Row<'_>| -> rusqlite::Result<MedicineHit> {
        Ok(MedicineHit {
            id: r.get(0)?,
            product_code: r.get(1)?,
            brand_name: r.get(2)?,
            generic_formula: r.get(3)?,
            strength: r.get(4)?,
            manufacturer: r.get(5)?,
            dosage_form: r.get(6)?,
            pack_label: r.get(7)?,
            rack_location: r.get(8)?,
            is_controlled_drug: r.get::<_, i64>(9)? == 1,
            is_active: r.get::<_, i64>(10)? == 1,
        })
    };
    let active = if include_inactive { 0 } else { 1 };
    let mut out: Vec<MedicineHit> = Vec::new();
    let mut st = conn.prepare(&format!(
        "SELECT {cols} FROM medicine_barcodes b JOIN medicines m ON m.id = b.medicine_id WHERE b.barcode = ?1 AND m.is_active >= ?2"
    ))?;
    for h in st.query_map(params![text.trim(), active], map)? {
        out.push(h?);
    }
    if let Some(q) = fts_prefix_query(text) {
        let mut st = conn.prepare(&format!(
            "SELECT {cols} FROM medicines_fts f JOIN medicines m ON m.id = f.rowid
             WHERE medicines_fts MATCH ?1 AND m.is_active >= ?2 ORDER BY bm25(medicines_fts), m.brand_name LIMIT ?3"
        ))?;
        for h in st.query_map(params![q, active, limit], map)? {
            let h = h?;
            if !out.iter().any(|o| o.id == h.id) {
                out.push(h);
            }
        }
    }
    out.truncate(limit as usize);
    Ok(out)
}
