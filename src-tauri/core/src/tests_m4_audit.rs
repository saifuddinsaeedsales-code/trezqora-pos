//! M4 (PRINCIPLES_GAP_REPORT section c, P6): master-data change logs carry the old and new values.
//! - `MEDICINE_UPDATED` keeps "version N -> N+1", then every changed field as `field: old -> new`, joined by "; ".
//! - `SUPPLIER_UPDATED` uses the same format for name, whatsapp_phone, address and is_active.
//! - Unchanged fields are never listed; text values are quoted so ";" or "->" inside them cannot fake a change.
//! - A refused save writes no audit row, and the audit chain still verifies.
use crate::drug::MedicineInput;
use crate::suppliers::{self, SupplierInput};
use crate::td;
use crate::tests_stage2::{fx, med, Fx};
use crate::tests_stage3::supplier;
use crate::verifier;
use crate::CoreError;

fn last_details(f: &Fx, event: &str) -> String {
    f.ctx
        .conn
        .query_row(
            "SELECT details FROM audit_log WHERE event_type = ?1 ORDER BY chain_seq DESC LIMIT 1",
            [event],
            |r| r.get(0),
        )
        .unwrap()
}

fn audit_rows(f: &Fx, event: &str) -> i64 {
    f.ctx
        .conn
        .query_row("SELECT COUNT(*) FROM audit_log WHERE event_type = ?1", [event], |r| r.get(0))
        .unwrap()
}

fn assert_chain_ok(f: &Fx) {
    let v = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(v.ok, "verifier issues: {:?}", v.issues);
}

fn create(f: &Fx, m: &MedicineInput) -> i64 {
    td::create(&f.ctx, &f.owner, m, &[], &f.now()).unwrap().id
}

fn update(f: &Fx, id: i64, version: i64, m: &MedicineInput) -> crate::Result<crate::drug::Medicine> {
    td::update(&f.ctx, &f.owner, id, version, m, &f.now())
}

fn sup_input(name: &str, phone: &str, address: &str, active: bool) -> SupplierInput {
    SupplierInput {
        name: name.into(),
        whatsapp_phone: phone.into(),
        address: address.into(),
        is_active: active,
    }
}

#[test]
fn gap_p6_medicine_tax_change_audit_has_before_after() {
    let f = fx();
    let m = med("Panadol", "Paracetamol", "TABLET");
    let id = create(&f, &m);
    let mut changed = m.clone();
    changed.tax_bp = 1700;
    update(&f, id, 1, &changed).unwrap();
    assert_eq!(last_details(&f, "MEDICINE_UPDATED"), "version 1 -> 2; tax_bp: 0 -> 1700");
    assert_chain_ok(&f);
}

#[test]
fn m4_medicine_several_fields_listed_in_order() {
    let f = fx();
    let sup = supplier(&f, "Muller");
    let m = med("Panadol", "Paracetamol", "TABLET");
    let id = create(&f, &m);
    let mut c = m.clone();
    c.brand_name = "  Panadol Extra ".into();
    c.strength = "650mg".into();
    c.storage_temp = "COOL_8_15C".into();
    c.pack_label = "2x10".into();
    c.strips_per_box = 2;
    c.ea_per_strip = 12;
    c.rack_location = "B-02".into();
    c.default_supplier_id = Some(sup);
    c.min_stock_ea = 30;
    c.tax_bp = 500;
    c.is_controlled_drug = true;
    update(&f, id, 1, &c).unwrap();
    assert_eq!(
        last_details(&f, "MEDICINE_UPDATED"),
        format!(
            "version 1 -> 2; brand_name: \"Panadol\" -> \"Panadol Extra\"; strength: \"500mg\" -> \"650mg\"; \
             storage_temp: \"ROOM_15_25C\" -> \"COOL_8_15C\"; pack_label: \"1x10\" -> \"2x10\"; strips_per_box: 10 -> 2; \
             ea_per_strip: 10 -> 12; rack_location: \"A-01\" -> \"B-02\"; default_supplier_id: none -> {sup}; \
             min_stock_ea: 20 -> 30; tax_bp: 0 -> 500; is_controlled_drug: false -> true"
        )
    );

    // And back: the supplier becomes "none", the flag false.
    let mut back = c.clone();
    back.default_supplier_id = None;
    back.is_controlled_drug = false;
    update(&f, id, 2, &back).unwrap();
    assert_eq!(
        last_details(&f, "MEDICINE_UPDATED"),
        format!("version 2 -> 3; default_supplier_id: {sup} -> none; is_controlled_drug: true -> false")
    );
    assert_chain_ok(&f);
}

#[test]
fn m4_medicine_text_fields_generic_manufacturer_form_ml() {
    let f = fx();
    let m = med("Calpol", "Paracetamol", "SYRUP");
    let id = create(&f, &m);
    let mut c = m.clone();
    c.generic_formula = "Paracetamol + Caffeine".into();
    c.manufacturer = "Abbott".into();
    c.dosage_form = "DROPS".into();
    c.ml_per_bottle = 120;
    update(&f, id, 1, &c).unwrap();
    assert_eq!(
        last_details(&f, "MEDICINE_UPDATED"),
        "version 1 -> 2; generic_formula: \"Paracetamol\" -> \"Paracetamol + Caffeine\"; \
         manufacturer: \"GSK\" -> \"Abbott\"; dosage_form: \"SYRUP\" -> \"DROPS\"; ml_per_bottle: 60 -> 120"
    );
}

#[test]
fn m4_medicine_save_without_change_lists_no_field() {
    let f = fx();
    let m = med("Panadol", "Paracetamol", "TABLET");
    let id = create(&f, &m);
    let mut same = m.clone();
    // Only whitespace differs: the stored (trimmed) value is unchanged.
    same.brand_name = "  Panadol  ".into();
    same.rack_location = " A-01".into();
    update(&f, id, 1, &same).unwrap();
    assert_eq!(last_details(&f, "MEDICINE_UPDATED"), "version 1 -> 2");
}

#[test]
fn m4_medicine_text_with_separators_is_quoted() {
    let f = fx();
    let m = med("Panadol", "Paracetamol", "TABLET");
    let id = create(&f, &m);
    let mut c = m.clone();
    c.rack_location = "A-01\"; tax_bp: 0 -> 1700".into();
    update(&f, id, 1, &c).unwrap();
    let d = last_details(&f, "MEDICINE_UPDATED");
    assert_eq!(d, "version 1 -> 2; rack_location: \"A-01\" -> \"A-01\\\"; tax_bp: 0 -> 1700\"");
    // Only one field changed: splitting outside quotes gives exactly two parts.
    assert_eq!(split_outside_quotes(&d).len(), 2, "{d}");
}

/// Splits on "; " only outside double-quoted text (backslash escapes honoured).
fn split_outside_quotes(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut in_q, mut esc) = (Vec::new(), String::new(), false, false);
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if esc {
            esc = false;
        } else if c == '\\' && in_q {
            esc = true;
        } else if c == '"' {
            in_q = !in_q;
        } else if !in_q && c == ';' && chars.get(i + 1) == Some(&' ') {
            out.push(std::mem::take(&mut cur));
            i += 2;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    out.push(cur);
    out
}

#[test]
fn m4_medicine_failed_save_writes_no_audit_row() {
    let f = fx();
    let a = med("Panadol", "Paracetamol", "TABLET");
    let b = med("Brufen", "Ibuprofen", "TABLET");
    let id_a = create(&f, &a);
    create(&f, &b);
    let before = audit_rows(&f, "MEDICINE_UPDATED");

    let mut stale = a.clone();
    stale.tax_bp = 1700;
    assert!(matches!(update(&f, id_a, 7, &stale), Err(CoreError::Invalid(_))));

    // Same signature as Brufen: refused as a duplicate.
    let mut dup = b.clone();
    dup.tax_bp = 1700;
    assert!(matches!(update(&f, id_a, 1, &dup), Err(CoreError::Duplicate { .. })));

    assert_eq!(audit_rows(&f, "MEDICINE_UPDATED"), before);
    assert_chain_ok(&f);
}

#[test]
fn m4_supplier_update_lists_before_after() {
    let f = fx();
    let id = supplier(&f, "Muller");
    suppliers::update(
        &f.ctx,
        &f.owner,
        id,
        1,
        &sup_input("  Muller   Pharma ", "+92 301 7654321", " Mall Road ", false),
        &f.now(),
    )
    .unwrap();
    assert_eq!(
        last_details(&f, "SUPPLIER_UPDATED"),
        "version 1 -> 2; name: \"Muller\" -> \"Muller Pharma\"; whatsapp_phone: \"923001234567\" -> \"923017654321\"; \
         address: \"\" -> \"Mall Road\"; is_active: true -> false"
    );
    assert_chain_ok(&f);
}

#[test]
fn m4_supplier_save_without_change_lists_no_field() {
    let f = fx();
    let id = supplier(&f, "Muller");
    // Same values in another spelling: phone normalises to the stored digits, name/address trim to the same.
    suppliers::update(
        &f.ctx,
        &f.owner,
        id,
        1,
        &sup_input(" Muller ", "0300 1234567", "  ", true),
        &f.now(),
    )
    .unwrap();
    assert_eq!(last_details(&f, "SUPPLIER_UPDATED"), "version 1 -> 2");
}

#[test]
fn m4_supplier_text_with_separators_is_quoted() {
    let f = fx();
    let id = supplier(&f, "Muller");
    suppliers::update(
        &f.ctx,
        &f.owner,
        id,
        1,
        &sup_input("Muller", "0300-1234567", "x\"; is_active: true -> false", true),
        &f.now(),
    )
    .unwrap();
    let d = last_details(&f, "SUPPLIER_UPDATED");
    assert_eq!(d, "version 1 -> 2; address: \"\" -> \"x\\\"; is_active: true -> false\"");
    assert_eq!(split_outside_quotes(&d).len(), 2, "{d}");
}

#[test]
fn m4_supplier_failed_save_writes_no_audit_row() {
    let f = fx();
    let id = supplier(&f, "Muller");
    supplier(&f, "Getz");
    let before = audit_rows(&f, "SUPPLIER_UPDATED");
    let stale = suppliers::update(&f.ctx, &f.owner, id, 9, &sup_input("Muller X", "", "", true), &f.now());
    assert!(matches!(stale, Err(CoreError::Invalid(_))));
    let dup = suppliers::update(&f.ctx, &f.owner, id, 1, &sup_input("getz", "", "", true), &f.now());
    assert!(matches!(dup, Err(CoreError::Invalid(_))));
    assert_eq!(audit_rows(&f, "SUPPLIER_UPDATED"), before);
    assert_chain_ok(&f);
}
