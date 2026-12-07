//! Standard Bulk Importer (Blueprint 4 TD01): 1-click template, `.csv`/`.xlsx` reading, Red/Green row preview,
//! all-or-nothing commit, and opening stock wrapped into one `GRN-OPENING` (PO type `OPENING_IMPORT`,
//! supplier `SYS-OPENING`, `OPENING_IN` movements, Owner PIN to confirm).
//!
//! The commit re-reads and re-validates the same file bytes and refuses unless the file digest equals the one the
//! Owner previewed and every row is green. Money text is parsed as decimal (never via float); Excel number cells
//! are first turned into their shortest decimal text, so `1.15` typed in Excel is parsed as "1.15".
use crate::audit::{self, Env};
use crate::auth;
use crate::chain::{items_digest_for, items_digest_from_lines, next_link, row_hash, spec_for, FieldVal};
use crate::drug::{self, clean_barcode, find_duplicate, MedicineInput};
use crate::expiry::parse_expiry;
use crate::ids::{next_doc_number, next_id};
use crate::money::{self, parse_percent_to_bp, parse_pkr_to_paisa};
use crate::stock::{append_movement, append_narcotics_receipt, MovementInput, NarcoticsReceipt};
use crate::util::hex_encode;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const COLUMNS: &[&str] = &[
    "Brand_Name",
    "Generic_Formula",
    "Strength",
    "Company",
    "Dosage_Form",
    "Pack_Label",
    "Storage_Temp",
    "Strips_Per_Box",
    "EA_Per_Strip",
    "Ml_Per_Bottle",
    "Rack_Location",
    "Min_Stock_EA",
    "Tax_Percent",
    "Controlled_Drug",
    "Barcode_1D",
    "Default_Supplier",
    "Opening_Batch",
    "Opening_Expiry",
    "Opening_Qty_EA",
    "Opening_Cost_PKR",
    "Opening_MRP_PKR",
];
pub const REQUIRED_COLUMNS: &[&str] = &["Brand_Name", "Generic_Formula", "Dosage_Form", "Strips_Per_Box", "EA_Per_Strip"];
const OPENING_COLUMNS: &[&str] = &[
    "Opening_Batch",
    "Opening_Expiry",
    "Opening_Qty_EA",
    "Opening_Cost_PKR",
    "Opening_MRP_PKR",
];
pub const MAX_ROWS: usize = 50_000;
pub const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
/// Preview rows returned to the UI (every red row is always included).
const PREVIEW_ROWS: usize = 500;
const MAX_OPENING_QTY: i64 = 10_000_000;

/// The 1-click template: header row plus one example row (UTF-8 CSV, opens in Excel).
pub fn template_csv() -> String {
    let example = [
        "Panadol",
        "Paracetamol",
        "500mg",
        "GSK",
        "TABLET",
        "1x10",
        "ROOM_15_25C",
        "10",
        "10",
        "0",
        "A-01",
        "20",
        "0",
        "N",
        "8961234567890",
        "",
        "B2401",
        "12/27",
        "100",
        "1.50",
        "2.20",
    ];
    format!("{}\r\n{}\r\n", COLUMNS.join(","), example.join(","))
}

/// Raw sheet: header names and data rows as text. `row_no` is the spreadsheet row (header = 1).
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<(usize, Vec<String>)>,
}

pub fn file_digest(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn ext(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Reads `.csv` (UTF-8, optional BOM) or `.xlsx`/`.xlsm`/`.xls`/`.ods` (first sheet).
pub fn read_table(file_name: &str, bytes: &[u8]) -> Result<Table> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CoreError::Invalid("file is larger than 25 MB".into()));
    }
    let mut all: Vec<Vec<String>> = match ext(file_name).as_str() {
        "csv" => read_csv(bytes)?,
        "xlsx" | "xlsm" | "xls" | "ods" => read_sheet(bytes)?,
        _ => return Err(CoreError::Invalid("choose a .csv or .xlsx file".into())),
    };
    if all.is_empty() {
        return Err(CoreError::Invalid("the file is empty".into()));
    }
    let headers: Vec<String> = all.remove(0).into_iter().map(|h| h.trim().to_string()).collect();
    let rows: Vec<(usize, Vec<String>)> = all
        .into_iter()
        .enumerate()
        .map(|(i, r)| (i + 2, r))
        .filter(|(_, r)| r.iter().any(|c| !c.trim().is_empty()))
        .collect();
    if rows.len() > MAX_ROWS {
        return Err(CoreError::Invalid(format!("the file has more than {MAX_ROWS} rows; split it")));
    }
    Ok(Table { headers, rows })
}

fn read_csv(bytes: &[u8]) -> Result<Vec<Vec<String>>> {
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut rdr = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(body);
    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| CoreError::Invalid(format!("CSV could not be read (save it as UTF-8 CSV): {e}")))?;
        out.push(rec.iter().map(str::to_string).collect());
        if out.len() > MAX_ROWS + 1 {
            break;
        }
    }
    Ok(out)
}

fn read_sheet(bytes: &[u8]) -> Result<Vec<Vec<String>>> {
    use calamine::Reader;
    let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|e| CoreError::Invalid(format!("spreadsheet could not be opened: {e}")))?;
    let range = book
        .worksheet_range_at(0)
        .ok_or_else(|| CoreError::Invalid("the spreadsheet has no sheets".into()))?
        .map_err(|e| CoreError::Invalid(format!("first sheet could not be read: {e}")))?;
    let mut out = Vec::new();
    for row in range.rows() {
        out.push(row.iter().map(cell_text).collect());
        if out.len() > MAX_ROWS + 1 {
            break;
        }
    }
    Ok(out)
}

/// Spreadsheet cell -> text. Numbers become their shortest decimal text; dates become `YYYY-MM-DD`.
fn cell_text(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) if f.is_finite() => format!("{f}"),
        Data::Float(_) => "#INVALID".into(),
        Data::Bool(b) => if *b { "1" } else { "0" }.into(),
        Data::DateTime(d) => {
            let (y, m, day, ..) = d.to_ymd_hms_milli();
            format!("{y:04}-{m:02}-{day:02}")
        }
        Data::DateTimeIso(s) => s.get(..10).unwrap_or(s).to_string(),
        Data::DurationIso(_) | Data::Error(_) => "#INVALID".into(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpeningBatch {
    pub batch_number: String,
    pub expiry_date: String,
    pub qty_ea: i64,
    pub cost_per_ea_paisa: i64,
    pub mrp_per_ea_paisa: i64,
}

#[derive(Clone, Debug)]
pub struct ParsedRow {
    pub row_no: usize,
    pub medicine: MedicineInput,
    pub barcode: Option<String>,
    pub opening: Option<OpeningBatch>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RowReport {
    pub row_no: usize,
    pub ok: bool,
    pub brand_name: String,
    pub generic_formula: String,
    pub has_opening: bool,
    pub errors: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub file_digest: String,
    pub total_rows: usize,
    pub valid_rows: usize,
    pub invalid_rows: usize,
    pub opening_rows: usize,
    pub opening_qty_ea: i64,
    pub opening_cost_paisa: i64,
    /// Problems with the file itself (missing/unknown columns). Any entry blocks the import.
    pub file_errors: Vec<String>,
    pub can_import: bool,
    pub rows: Vec<RowReport>,
    pub rows_truncated: bool,
}

/// Whole number cell: digits, optionally followed by `.0...` (how spreadsheets print whole numbers). Empty = default.
fn int_field(v: &str, name: &str, default: i64, errs: &mut Vec<String>) -> i64 {
    let t = v.trim();
    if t.is_empty() {
        return default;
    }
    let (whole, frac) = t.split_once('.').unwrap_or((t, ""));
    if !frac.bytes().all(|b| b == b'0') {
        errs.push(format!("{name} must be a whole number"));
        return default;
    }
    match money::parse_decimal_scaled(whole, 0, name) {
        Ok(n) => n,
        Err(e) => {
            errs.push(e.to_string());
            default
        }
    }
}

fn yes_no(v: &str, errs: &mut Vec<String>) -> bool {
    match v.trim().to_ascii_uppercase().as_str() {
        "Y" | "YES" | "1" | "TRUE" => true,
        "" | "N" | "NO" | "0" | "FALSE" => false,
        other => {
            errs.push(format!("Controlled_Drug \"{other}\" must be Y or N"));
            false
        }
    }
}

fn upper_enum(v: &str, default: &str) -> String {
    let t = v.trim();
    if t.is_empty() {
        default.to_string()
    } else {
        t.to_ascii_uppercase().replace([' ', '-'], "_")
    }
}

/// Validates the whole file against the DB. Returns the preview and the parsed rows (all rows, red or green).
pub fn validate(conn: &Connection, table: &Table, today_local: &str, digest: &str) -> Result<(Preview, Vec<ParsedRow>)> {
    let mut file_errors = Vec::new();
    let mut col: HashMap<&'static str, usize> = HashMap::new();
    for (i, h) in table.headers.iter().enumerate() {
        match COLUMNS.iter().find(|c| c.eq_ignore_ascii_case(h)) {
            Some(c) => {
                if col.insert(c, i).is_some() {
                    file_errors.push(format!("column {c} appears twice"));
                }
            }
            None if h.is_empty() => {}
            None => file_errors.push(format!("unknown column \"{h}\" (use the template)")),
        }
    }
    for r in REQUIRED_COLUMNS {
        if !col.contains_key(r) {
            file_errors.push(format!("required column {r} is missing"));
        }
    }
    if table.rows.is_empty() {
        file_errors.push("the file has no data rows".into());
    }

    let suppliers: Vec<(i64, String, String)> = {
        let mut st = conn.prepare(
            "SELECT id, lower(supplier_code), lower(name) FROM suppliers WHERE is_active = 1 AND supplier_code <> 'SYS-OPENING'",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let mut seen_sig: HashMap<String, usize> = HashMap::new();
    let mut seen_bc: HashMap<String, usize> = HashMap::new();
    let mut parsed = Vec::with_capacity(table.rows.len());
    let mut reports = Vec::with_capacity(table.rows.len());
    let (mut opening_rows, mut opening_qty, mut opening_cost) = (0usize, 0i64, 0i64);

    for (row_no, cells) in &table.rows {
        let get = |name: &str| -> &str { col.get(name).and_then(|i| cells.get(*i)).map_or("", |s| s.as_str()) };
        let mut errs: Vec<String> = Vec::new();
        let supplier = get("Default_Supplier").trim().to_lowercase();
        let default_supplier_id = if supplier.is_empty() {
            None
        } else {
            match suppliers.iter().find(|(_, c, n)| *c == supplier || *n == supplier) {
                Some((id, ..)) => Some(*id),
                None => {
                    errs.push(format!("supplier \"{}\" not found", get("Default_Supplier").trim()));
                    None
                }
            }
        };
        let tax_bp = match get("Tax_Percent").trim() {
            "" => 0,
            t => parse_percent_to_bp(t).unwrap_or_else(|e| {
                errs.push(e.to_string());
                0
            }),
        };
        let med = MedicineInput {
            brand_name: get("Brand_Name").trim().to_string(),
            generic_formula: get("Generic_Formula").trim().to_string(),
            strength: get("Strength").trim().to_string(),
            manufacturer: get("Company").trim().to_string(),
            dosage_form: upper_enum(get("Dosage_Form"), ""),
            storage_temp: upper_enum(get("Storage_Temp"), "ROOM_15_25C"),
            pack_label: match get("Pack_Label").trim() {
                "" => "1x10".to_string(),
                p => p.to_string(),
            },
            strips_per_box: int_field(get("Strips_Per_Box"), "Strips_Per_Box", 0, &mut errs),
            ea_per_strip: int_field(get("EA_Per_Strip"), "EA_Per_Strip", 0, &mut errs),
            ml_per_bottle: int_field(get("Ml_Per_Bottle"), "Ml_Per_Bottle", 0, &mut errs),
            rack_location: get("Rack_Location").trim().to_string(),
            default_supplier_id,
            min_stock_ea: int_field(get("Min_Stock_EA"), "Min_Stock_EA", 20, &mut errs),
            tax_bp,
            is_controlled_drug: yes_no(get("Controlled_Drug"), &mut errs),
        };
        for p in med.problems() {
            if !errs.contains(&p) {
                errs.push(p);
            }
        }
        if med.dosage_form.is_empty() {
            errs.retain(|e| !e.starts_with("dosage form must be"));
            errs.push("Dosage_Form is required".into());
        }
        let sig = med.dedup_signature();
        if let Some(first) = seen_sig.get(&sig) {
            errs.push(format!("duplicate of row {first} in this file"));
        } else {
            seen_sig.insert(sig.clone(), *row_no);
            if let Some(code) = find_duplicate(conn, &sig, None)? {
                errs.push(format!("already exists as {code}"));
            }
        }
        let barcode = match get("Barcode_1D").trim() {
            "" => None,
            b => match clean_barcode(b) {
                Ok(bc) => {
                    if let Some(first) = seen_bc.get(&bc) {
                        errs.push(format!("barcode {bc} is also on row {first}"));
                    } else if let Some(code) = drug::barcode_owner(conn, &bc)? {
                        errs.push(format!("barcode {bc} is already used by {code}"));
                    }
                    seen_bc.entry(bc.clone()).or_insert(*row_no);
                    Some(bc)
                }
                Err(e) => {
                    errs.push(e.to_string());
                    None
                }
            },
        };
        let any_opening = OPENING_COLUMNS.iter().any(|c| !get(c).trim().is_empty());
        let opening = if any_opening {
            let missing: Vec<&str> = OPENING_COLUMNS.iter().copied().filter(|c| get(c).trim().is_empty()).collect();
            if !missing.is_empty() {
                errs.push(format!("opening stock needs all of: {}", missing.join(", ")));
                None
            } else {
                let batch = get("Opening_Batch").trim().to_string();
                if batch.chars().count() > 40 {
                    errs.push("Opening_Batch is longer than 40 characters".into());
                }
                let expiry = parse_expiry(get("Opening_Expiry")).unwrap_or_else(|e| {
                    errs.push(e.to_string());
                    String::new()
                });
                if !expiry.is_empty() && expiry.as_str() < today_local {
                    errs.push(format!("opening batch already expired on {expiry}"));
                }
                let qty = int_field(get("Opening_Qty_EA"), "Opening_Qty_EA", 0, &mut errs);
                if !(1..=MAX_OPENING_QTY).contains(&qty) {
                    errs.push(format!("Opening_Qty_EA must be between 1 and {MAX_OPENING_QTY}"));
                }
                let cost = parse_pkr_to_paisa(get("Opening_Cost_PKR")).unwrap_or_else(|e| {
                    errs.push(format!("Opening_Cost_PKR: {e}"));
                    0
                });
                let mrp = parse_pkr_to_paisa(get("Opening_MRP_PKR")).unwrap_or_else(|e| {
                    errs.push(format!("Opening_MRP_PKR: {e}"));
                    0
                });
                if mrp <= 0 {
                    errs.push("Opening_MRP_PKR must be greater than 0".into());
                }
                Some(OpeningBatch {
                    batch_number: batch,
                    expiry_date: expiry,
                    qty_ea: qty,
                    cost_per_ea_paisa: cost,
                    mrp_per_ea_paisa: mrp,
                })
            }
        } else {
            None
        };
        if let (Some(o), true) = (&opening, errs.is_empty()) {
            match money::mul(o.qty_ea, o.cost_per_ea_paisa, "opening cost") {
                Ok(v) => {
                    opening_rows += 1;
                    opening_qty = money::add(opening_qty, o.qty_ea, "opening quantity")?;
                    opening_cost = money::add(opening_cost, v, "opening cost")?;
                }
                Err(e) => errs.push(e.to_string()),
            }
        }
        reports.push(RowReport {
            row_no: *row_no,
            ok: errs.is_empty(),
            brand_name: med.brand_name.clone(),
            generic_formula: med.generic_formula.clone(),
            has_opening: opening.is_some(),
            errors: errs,
        });
        parsed.push(ParsedRow {
            row_no: *row_no,
            medicine: med,
            barcode,
            opening,
        });
    }

    let invalid = reports.iter().filter(|r| !r.ok).count();
    let total = reports.len();
    let mut shown: Vec<RowReport> = Vec::new();
    let mut green_shown = 0usize;
    for r in reports {
        if !r.ok {
            shown.push(r);
        } else if green_shown < PREVIEW_ROWS {
            green_shown += 1;
            shown.push(r);
        }
    }
    let preview = Preview {
        file_digest: digest.to_string(),
        total_rows: total,
        valid_rows: total - invalid,
        invalid_rows: invalid,
        opening_rows,
        opening_qty_ea: opening_qty,
        opening_cost_paisa: opening_cost,
        can_import: file_errors.is_empty() && invalid == 0 && total > 0,
        file_errors,
        rows_truncated: shown.len() < total,
        rows: shown,
    };
    Ok((preview, parsed))
}

/// Preview a file (read-only).
pub fn preview(conn: &Connection, file_name: &str, bytes: &[u8], today_local: &str) -> Result<Preview> {
    let table = read_table(file_name, bytes)?;
    Ok(validate(conn, &table, today_local, &file_digest(bytes))?.0)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub medicines_created: usize,
    pub barcodes_created: usize,
    pub opening_batches: usize,
    pub grn_number: Option<String>,
    pub po_number: Option<String>,
    pub medicine_ids: Vec<i64>,
}

/// Commits a previewed file all-or-nothing. Owner PIN first (its failure counter persists), then one atomic
/// transaction: medicines, barcodes and, when present, one `GRN-OPENING` with its PO, lines, batches,
/// `OPENING_IN` movements and narcotics `RECEIPT` rows. Any error rolls the whole import back.
/// What the Owner confirmed in the preview.
pub struct CommitRequest<'a> {
    pub owner_id: i64,
    pub owner_pin: &'a str,
    pub file_name: &'a str,
    pub bytes: &'a [u8],
    pub expected_digest: &'a str,
    pub today_local: &'a str,
}

pub fn commit(conn: &Connection, env: &Env, req: &CommitRequest<'_>, now: &str) -> Result<ImportResult> {
    let CommitRequest {
        owner_id,
        owner_pin,
        file_name,
        bytes,
        expected_digest,
        today_local,
    } = *req;
    drug::require_primary(conn, env)?;
    let digest = file_digest(bytes);
    if digest != expected_digest {
        return Err(CoreError::Invalid(
            "the file changed since it was previewed; preview it again".into(),
        ));
    }
    let table = read_table(file_name, bytes)?;
    let (pv, rows) = validate(conn, &table, today_local, &digest)?;
    if !pv.can_import {
        return Err(CoreError::Invalid(format!(
            "import refused: {} red row(s){}; fix the file and preview again",
            pv.invalid_rows,
            if pv.file_errors.is_empty() { "" } else { " and file errors" }
        )));
    }
    auth::approve_with_owner_pin(conn, env, owner_id, owner_pin, "BULK_IMPORT", &digest[..16], now)?;
    crate::db::atomic(conn, |_| false, || post_import(conn, env, owner_id, &rows, &digest, now))
}

fn post_import(conn: &Connection, env: &Env, owner_id: i64, rows: &[ParsedRow], digest: &str, now: &str) -> Result<ImportResult> {
    let mut ids = Vec::with_capacity(rows.len());
    let mut barcodes = 0usize;
    for r in rows {
        let (id, _code) =
            drug::insert_medicine(conn, env, &r.medicine, now).map_err(|e| CoreError::Invalid(format!("row {}: {e}", r.row_no)))?;
        if let Some(bc) = &r.barcode {
            drug::insert_barcode(conn, env, id, bc, "UNIT").map_err(|e| CoreError::Invalid(format!("row {}: {e}", r.row_no)))?;
            barcodes += 1;
        }
        ids.push(id);
    }
    let opening: Vec<(i64, &ParsedRow, &OpeningBatch)> = rows
        .iter()
        .zip(ids.iter())
        .filter_map(|(r, id)| r.opening.as_ref().map(|o| (*id, r, o)))
        .collect();
    let (grn_number, po_number) = if opening.is_empty() {
        (None, None)
    } else {
        let (g, p) = post_opening_grn(conn, env, owner_id, &opening, now)?;
        (Some(g), Some(p))
    };
    audit::log(
        conn,
        env,
        "BULK_IMPORT_COMMITTED",
        Some(owner_id),
        grn_number.as_deref().unwrap_or(""),
        &format!("{} medicines, {} opening batches, file {}", ids.len(), opening.len(), &digest[..16]),
        now,
    )?;
    Ok(ImportResult {
        medicines_created: ids.len(),
        barcodes_created: barcodes,
        opening_batches: opening.len(),
        grn_number,
        po_number,
        medicine_ids: ids,
    })
}

/// One `GRN-OPENING`: OPENING_IMPORT PO (already completed), PO lines, chained GRN header with items digest,
/// GRN lines, paid batches and chained `OPENING_IN` movements (plus narcotics RECEIPT rows for controlled drugs).
fn post_opening_grn(
    conn: &Connection,
    env: &Env,
    owner_id: i64,
    lines: &[(i64, &ParsedRow, &OpeningBatch)],
    now: &str,
) -> Result<(String, String)> {
    let supplier_id: i64 = conn
        .query_row("SELECT id FROM suppliers WHERE supplier_code = 'SYS-OPENING'", [], |r| r.get(0))
        .optional()?
        .ok_or_else(|| CoreError::Invalid("system supplier SYS-OPENING is missing".into()))?;
    let po_number = next_doc_number(conn, env.counter_id, &env.counter_code, "PO")?;
    let po_id = next_id(conn, "purchase_orders", env.counter_id)?;
    conn.execute(
        "INSERT INTO purchase_orders(id, po_number, supplier_id, po_type, status, created_by, approved_by, approved_at, created_at)
         VALUES (?1, ?2, ?3, 'OPENING_IMPORT', 'COMPLETED_LOCKED', ?4, ?4, ?5, ?5)",
        params![po_id, po_number, supplier_id, owner_id, now],
    )?;
    let mut po_item_ids = Vec::with_capacity(lines.len());
    let mut total_cost = 0i64;
    for (mid, _, o) in lines {
        let pid = next_id(conn, "po_items", env.counter_id)?;
        conn.execute(
            "INSERT INTO po_items(id, po_id, medicine_id, ordered_ea, received_ea, expected_cost_per_ea_paisa) VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
            params![pid, po_id, mid, o.qty_ea, o.cost_per_ea_paisa],
        )?;
        po_item_ids.push(pid);
        total_cost = money::add(
            total_cost,
            money::mul(o.qty_ea, o.cost_per_ea_paisa, "opening cost")?,
            "opening cost",
        )?;
    }

    let grn_number = next_doc_number(conn, env.counter_id, &env.counter_code, "GRN-OPENING")?;
    let grn_id = next_id(conn, "grns", env.counter_id)?;
    let first_item = next_id(conn, "grn_items", env.counter_id)?;
    // grn_items columns in table order (the items digest hashes `SELECT *` order).
    let mut digest_lines = Vec::with_capacity(lines.len());
    let mut item_ids = Vec::with_capacity(lines.len());
    for (i, ((mid, _, o), pid)) in lines.iter().zip(po_item_ids.iter()).enumerate() {
        let item_id = first_item
            .checked_add(i as i64)
            .ok_or_else(|| CoreError::Invalid("id space exhausted".into()))?;
        item_ids.push(item_id);
        digest_lines.push(vec![
            FieldVal::Int(item_id),
            FieldVal::Int(grn_id),
            FieldVal::Int(*pid),
            FieldVal::Int(*mid),
            FieldVal::text(&o.batch_number),
            FieldVal::text(&o.expiry_date),
            FieldVal::text(""),
            FieldVal::Int(o.qty_ea),
            FieldVal::Int(0),
            FieldVal::Int(o.cost_per_ea_paisa),
            FieldVal::Int(o.mrp_per_ea_paisa),
        ]);
    }
    let items_digest = items_digest_from_lines(&digest_lines);

    let link = next_link(conn, &env.chain_key, "grns", env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(&grn_number),
        FieldVal::Int(po_id),
        FieldVal::Int(supplier_id),
        FieldVal::text(""),
        FieldVal::Int(total_cost),
        FieldVal::Int(owner_id),
        FieldVal::text(&items_digest),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, "grns", env.counter_id, link.chain_seq, &fields)?;
    conn.execute(
        "INSERT INTO grns(id, grn_number, counter_id, po_id, supplier_id, supplier_invoice_no, total_cost_paisa, received_by, items_digest,
            chain_seq, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            grn_id,
            grn_number,
            env.counter_id,
            po_id,
            supplier_id,
            total_cost,
            owner_id,
            items_digest,
            link.chain_seq,
            link.prev_hash,
            hash,
            now
        ],
    )?;

    for (((mid, row, o), pid), item_id) in lines.iter().zip(po_item_ids.iter()).zip(item_ids.iter()) {
        conn.execute(
            "INSERT INTO grn_items(id, grn_id, po_item_id, medicine_id, batch_number, expiry_date, drap_serial, received_ea, received_foc_ea,
                cost_per_ea_paisa, mrp_per_ea_paisa)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7, 0, ?8, ?9)",
            params![item_id, grn_id, pid, mid, o.batch_number, o.expiry_date, o.qty_ea, o.cost_per_ea_paisa, o.mrp_per_ea_paisa],
        )?;
        let batch_id = next_id(conn, "stock_batches", env.counter_id)?;
        // The cache starts at 0; the OPENING_IN movement below is what puts the stock in.
        conn.execute(
            "INSERT INTO stock_batches(id, medicine_id, grn_id, grn_item_id, po_item_id, batch_number, expiry_date, is_foc,
                cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, remaining_ea, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, 0, ?11)",
            params![
                batch_id,
                mid,
                grn_id,
                item_id,
                pid,
                o.batch_number,
                o.expiry_date,
                o.cost_per_ea_paisa,
                o.mrp_per_ea_paisa,
                o.qty_ea,
                now
            ],
        )?;
        append_movement(
            conn,
            env,
            &MovementInput {
                batch_id,
                medicine_id: *mid,
                movement_type: "OPENING_IN",
                qty_ea: o.qty_ea,
                ref_type: "GRN-OPENING",
                ref_number: &grn_number,
                user_id: owner_id,
            },
            now,
        )?;
        if row.medicine.is_controlled_drug {
            append_narcotics_receipt(
                conn,
                env,
                &NarcoticsReceipt {
                    medicine_id: *mid,
                    batch_id,
                    qty_in_ea: o.qty_ea,
                    ref_number: &grn_number,
                    user_id: owner_id,
                },
                now,
            )?;
        }
    }

    // Defence in depth: the stored lines must hash to the digest written in the chained header.
    let spec = spec_for("grns")?;
    if let Some(items) = &spec.items {
        if items_digest_for(conn, items, grn_id)? != items_digest {
            return Err(CoreError::Invalid("GRN line digest mismatch; import rolled back".into()));
        }
    }
    Ok((grn_number, po_number))
}
