//! In-memory medicine index (DashMap) for sub-millisecond barcode lookups (Blueprint 0 performance targets).
//! Stage 2 keeps it in sync: every TD01 write calls `refresh_medicine` (or `load` after a bulk import).
use crate::Result;
use dashmap::DashMap;
use rusqlite::{Connection, OptionalExtension};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MedicineSummary {
    pub id: i64,
    pub product_code: String,
    pub brand_name: String,
    pub generic_formula: String,
    pub strength: String,
    pub is_controlled: bool,
}

#[derive(Default)]
pub struct MedicineIndex {
    by_barcode: DashMap<String, (i64, i64)>,
    by_id: DashMap<i64, MedicineSummary>,
}

impl MedicineIndex {
    pub fn new() -> Self {
        MedicineIndex::default()
    }

    pub fn load(conn: &Connection) -> Result<Self> {
        let idx = MedicineIndex::new();
        let mut st = conn.prepare(
            "SELECT id, product_code, brand_name, generic_formula, strength, is_controlled_drug FROM medicines WHERE is_active = 1",
        )?;
        let rows = st.query_map([], |r| {
            Ok(MedicineSummary {
                id: r.get(0)?,
                product_code: r.get(1)?,
                brand_name: r.get(2)?,
                generic_formula: r.get(3)?,
                strength: r.get(4)?,
                is_controlled: r.get::<_, i64>(5)? == 1,
            })
        })?;
        for m in rows {
            let m = m?;
            idx.by_id.insert(m.id, m);
        }
        let mut st = conn.prepare("SELECT b.barcode, b.medicine_id, b.pack_multiplier_ea FROM medicine_barcodes b JOIN medicines m ON m.id = b.medicine_id WHERE m.is_active = 1")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
        for b in rows {
            let (code, mid, mult) = b?;
            idx.by_barcode.insert(code, (mid, mult));
        }
        Ok(idx)
    }

    /// Re-reads one medicine and its barcodes after a TD01 write (inactive medicines drop out of the index).
    pub fn refresh_medicine(&self, conn: &Connection, id: i64) -> Result<()> {
        self.remove_medicine(id);
        let row = conn
            .query_row(
                "SELECT id, product_code, brand_name, generic_formula, strength, is_controlled_drug FROM medicines WHERE id = ?1 AND is_active = 1",
                [id],
                |r| {
                    Ok(MedicineSummary {
                        id: r.get(0)?,
                        product_code: r.get(1)?,
                        brand_name: r.get(2)?,
                        generic_formula: r.get(3)?,
                        strength: r.get(4)?,
                        is_controlled: r.get::<_, i64>(5)? == 1,
                    })
                },
            )
            .optional()?;
        if let Some(m) = row {
            self.by_id.insert(m.id, m);
            let mut st = conn.prepare("SELECT barcode, pack_multiplier_ea FROM medicine_barcodes WHERE medicine_id = ?1")?;
            let rows = st.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for b in rows {
                let (code, mult) = b?;
                self.by_barcode.insert(code, (id, mult));
            }
        }
        Ok(())
    }

    pub fn upsert_medicine(&self, m: MedicineSummary) {
        self.by_id.insert(m.id, m);
    }

    pub fn upsert_barcode(&self, barcode: &str, medicine_id: i64, pack_multiplier_ea: i64) {
        self.by_barcode.insert(barcode.to_string(), (medicine_id, pack_multiplier_ea));
    }

    pub fn remove_medicine(&self, id: i64) {
        self.by_id.remove(&id);
        self.by_barcode.retain(|_, v| v.0 != id);
    }

    /// (medicine_id, pack_multiplier_ea)
    pub fn lookup_barcode(&self, barcode: &str) -> Option<(i64, i64)> {
        self.by_barcode.get(barcode).map(|v| *v)
    }

    pub fn get(&self, id: i64) -> Option<MedicineSummary> {
        self.by_id.get(&id).map(|v| v.clone())
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}
