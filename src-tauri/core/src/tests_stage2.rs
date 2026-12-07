//! Stage 2 mandatory tests (Blueprint section 6): normalization, duplicate block, syrup requires ml, importer
//! preview/validation/all-or-nothing, paisa conversion. Plus: unit conversion exactness/rounding/overflow,
//! expiry = last day of month, FTS5 prefix search, GRN-OPENING chain + rollback, role re-checks, discount
//! precedence, kits, salt pairs, barcode multipliers and index sync.
use crate::app::{self, AppPaths, CoreContext, SetupInput};
use crate::auth::{self, AuthUser, Role};
use crate::chain::{self, ChainIssue};
use crate::discount::DiscountInput;
use crate::drug::{self, normalize, MedicineInput};
use crate::expiry::{last_day_of_month, local_date, parse_expiry};
use crate::importer;
use crate::kits::{formula_salts, KitInput, KitItem, SaltPair};
use crate::license::LicensePayload;
use crate::machine::{FixedProbe, MachineId, MachineParts};
use crate::money::{format_paisa, parse_decimal_scaled, parse_percent_to_bp, parse_pkr_to_paisa};
use crate::td::{self, NewBarcode};
use crate::units::{barcode_multiplier, bottles_for_ml, Pack, PackQty, Rounding, Unit, MAX_EA_PER_BOX};
use crate::util::{Clock, FixedClock};
use crate::{vendor, CoreError};
use rusqlite::params;

const T0: &str = "2026-12-07 10:00:00";
pub(crate) const OWNER_PIN: &str = "123456";

pub(crate) struct Fx {
    pub(crate) _dir: tempfile::TempDir,
    pub(crate) ctx: CoreContext,
    pub(crate) clock: FixedClock,
    pub(crate) owner: AuthUser,
    pub(crate) cashier: AuthUser,
}

impl Fx {
    pub(crate) fn now(&self) -> String {
        self.clock.now_utc()
    }
}

pub(crate) fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let paths = AppPaths {
        data_dir: root.join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join("fallback"),
    };
    let sk = vendor::new_signing_key();
    let pk = sk.verifying_key();
    let probe = FixedProbe(MachineParts {
        board: Some("BOARD-S2-1111".into()),
        cpu: Some("CPU-S2-2222".into()),
        disk: Some("DISK-S2-3333".into()),
    });
    let machine = {
        use crate::machine::HardwareProbe;
        MachineId::from_parts(&probe.probe())
    };
    let key = vendor::issue_license(
        &sk,
        &LicensePayload {
            v: 1,
            license_id: "LIC-S2".into(),
            customer: "Test".into(),
            machine_id: machine.to_string(),
            plan: "SINGLE".into(),
            max_counters: 1,
            issued_at: "2026-12-01".into(),
            expiry_date: "2027-12-07".into(),
        },
    )
    .unwrap();
    let clock = FixedClock::new(T0);
    let input = SetupInput {
        license_key: key,
        pharmacy_name: "Test Pharmacy".into(),
        pharmacy_address: String::new(),
        pharmacy_phone: String::new(),
        owner_username: "owner".into(),
        owner_full_name: "Test Owner".into(),
        owner_pin: OWNER_PIN.into(),
        printer_name: String::new(),
        printer_connection: "USB".into(),
        printer_address: String::new(),
        paper_width_mm: 80,
        receipt_header: String::new(),
        receipt_footer: String::new(),
        receipt_language: "EN".into(),
        backup_local_dir: String::new(),
        backup_usb_drive: String::new(),
        backup_sync_folder: String::new(),
    };
    let (ctx, _) = app::first_time_setup(&paths, &input, &probe, &pk, &clock).unwrap();
    auth::create_user(&ctx.conn, 1, "cash", "Cashier One", Role::Cashier, "4321", T0).unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, T0).unwrap();
    let cashier = auth::login(&ctx.conn, &ctx.env, "cash", "4321", T0).unwrap();
    Fx {
        _dir: dir,
        ctx,
        clock,
        owner,
        cashier,
    }
}

pub(crate) fn med(brand: &str, formula: &str, form: &str) -> MedicineInput {
    MedicineInput {
        brand_name: brand.into(),
        generic_formula: formula.into(),
        strength: "500mg".into(),
        manufacturer: "GSK".into(),
        dosage_form: form.into(),
        storage_temp: "ROOM_15_25C".into(),
        pack_label: "1x10".into(),
        strips_per_box: 10,
        ea_per_strip: 10,
        ml_per_bottle: if ["SYRUP", "DROPS"].contains(&form) { 60 } else { 0 },
        rack_location: "A-01".into(),
        default_supplier_id: None,
        min_stock_ea: 20,
        tax_bp: 0,
        is_controlled_drug: false,
    }
}

fn count(f: &Fx, sql: &str) -> i64 {
    f.ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn is_forbidden<T: std::fmt::Debug>(r: crate::Result<T>) -> bool {
    matches!(r, Err(CoreError::Forbidden(_)))
}

// ------------------------------------------------------------------ unit conversion

#[test]
fn conversion_is_exact_both_ways() {
    let p = Pack::new(3, 10).unwrap();
    assert_eq!(p.ea_per_box(), 30);
    assert_eq!(
        p.to_ea(PackQty {
            boxes: 2,
            strips: 1,
            ea: 4
        })
        .unwrap(),
        74
    );
    assert_eq!(
        p.split_ea(74).unwrap(),
        PackQty {
            boxes: 2,
            strips: 1,
            ea: 4
        }
    );
    for ea in 0..=500 {
        assert_eq!(p.to_ea(p.split_ea(ea).unwrap()).unwrap(), ea, "round trip {ea}");
        let s = p.split_ea(ea).unwrap();
        assert!(s.strips < 3 && s.ea < 10);
    }
    assert_eq!(p.units_to_ea(4, Unit::Strip).unwrap(), 40);
    assert_eq!(p.units_to_ea(2, Unit::Box).unwrap(), 60);
}

#[test]
fn conversion_rounding_rules_are_explicit() {
    let p = Pack::new(3, 10).unwrap();
    // Exact accepts whole units only.
    assert_eq!(p.from_ea(60, Unit::Box, Rounding::Exact).unwrap().count, 2);
    assert!(p.from_ea(61, Unit::Box, Rounding::Exact).is_err());
    // Floor: whole units + leftover EA.
    let f = p.from_ea(74, Unit::Box, Rounding::Floor).unwrap();
    assert_eq!((f.count, f.remainder_ea), (2, 14));
    // Ceil: enough units to cover + surplus EA.
    let c = p.from_ea(74, Unit::Box, Rounding::Ceil).unwrap();
    assert_eq!((c.count, c.remainder_ea), (3, 16));
    let c = p.from_ea(60, Unit::Box, Rounding::Ceil).unwrap();
    assert_eq!((c.count, c.remainder_ea), (2, 0));
    let s = p.from_ea(25, Unit::Strip, Rounding::Ceil).unwrap();
    assert_eq!((s.count, s.remainder_ea), (3, 5));
    // Liquids always round up to whole bottles.
    assert_eq!(bottles_for_ml(150, 60).unwrap(), 3);
    assert_eq!(bottles_for_ml(120, 60).unwrap(), 2);
    assert_eq!(bottles_for_ml(0, 60).unwrap(), 0);
    assert!(bottles_for_ml(10, 0).is_err());
}

#[test]
fn conversion_rejects_bad_packs_negatives_and_overflow() {
    assert!(Pack::new(0, 10).is_err());
    assert!(Pack::new(10, 0).is_err());
    assert!(Pack::new(1001, 100).is_err(), "over MAX_EA_PER_BOX");
    assert!(Pack::new(i64::MAX, 2).is_err(), "multiply overflow is an error, not a wrap");
    assert!(Pack::new(1, MAX_EA_PER_BOX).is_ok());
    let p = Pack::new(10, 10).unwrap();
    assert!(p
        .to_ea(PackQty {
            boxes: -1,
            strips: 0,
            ea: 0
        })
        .is_err());
    assert!(p.split_ea(-5).is_err());
    assert!(p
        .to_ea(PackQty {
            boxes: i64::MAX / 50,
            strips: 0,
            ea: 0
        })
        .is_err());
    assert!(p
        .to_ea(PackQty {
            boxes: 0,
            strips: 0,
            ea: i64::MAX
        })
        .is_ok());
    assert!(p
        .to_ea(PackQty {
            boxes: 0,
            strips: 1,
            ea: i64::MAX
        })
        .is_err());
    assert!(p.units_to_ea(i64::MAX, Unit::Box).is_err());
    assert!(bottles_for_ml(i64::MAX, 2).is_ok());
}

#[test]
fn barcode_multiplier_comes_from_the_pack() {
    let p = Pack::new(3, 10).unwrap();
    assert_eq!(barcode_multiplier("UNIT", p).unwrap(), 1);
    assert_eq!(barcode_multiplier("STRIP", p).unwrap(), 10);
    assert_eq!(barcode_multiplier("BOX", p).unwrap(), 30);
    assert!(barcode_multiplier("CARTON", p).is_err());
}

// ------------------------------------------------------------------ money, percent, expiry

#[test]
fn paisa_conversion_rounds_half_up_without_floats() {
    assert_eq!(parse_pkr_to_paisa("12").unwrap(), 1200);
    assert_eq!(parse_pkr_to_paisa("12.5").unwrap(), 1250);
    assert_eq!(parse_pkr_to_paisa("12.34").unwrap(), 1234);
    assert_eq!(parse_pkr_to_paisa("12.345").unwrap(), 1235);
    assert_eq!(parse_pkr_to_paisa("12.3449").unwrap(), 1234, "only the first dropped digit decides");
    assert_eq!(parse_pkr_to_paisa("0.005").unwrap(), 1);
    assert_eq!(parse_pkr_to_paisa("0.004").unwrap(), 0);
    assert_eq!(parse_pkr_to_paisa(".5").unwrap(), 50);
    assert_eq!(parse_pkr_to_paisa(" 7. ").unwrap(), 700);
    assert_eq!(parse_pkr_to_paisa("1.15").unwrap(), 115, "the classic float trap is exact here");
    for bad in ["", "-1", "+1", "1,000", "1e3", "abc", "1.2.3", ".", "12 50"] {
        assert!(parse_pkr_to_paisa(bad).is_err(), "{bad:?} must be rejected");
    }
    assert!(parse_pkr_to_paisa("92233720368547758.08").is_err(), "overflow is an error");
    assert!(parse_pkr_to_paisa("99999999999999999999").is_err());
    assert_eq!(parse_percent_to_bp("17").unwrap(), 1700);
    assert_eq!(parse_percent_to_bp("17.5").unwrap(), 1750);
    assert_eq!(parse_percent_to_bp("0.125").unwrap(), 13);
    assert!(parse_percent_to_bp("100.01").is_err());
    assert_eq!(parse_decimal_scaled("42", 0, "n").unwrap(), 42);
    assert_eq!(format_paisa(123456), "1234.56");
    assert_eq!(format_paisa(-5), "-0.05");
}

#[test]
fn expiry_mm_yy_is_stored_as_last_day_of_month() {
    assert_eq!(parse_expiry("12/27").unwrap(), "2027-12-31");
    assert_eq!(parse_expiry("02/28").unwrap(), "2028-02-29", "leap year");
    assert_eq!(parse_expiry("02/27").unwrap(), "2027-02-28");
    assert_eq!(parse_expiry("4/26").unwrap(), "2026-04-30");
    assert_eq!(parse_expiry("06/2029").unwrap(), "2029-06-30");
    assert_eq!(parse_expiry("2027-05-15").unwrap(), "2027-05-15", "a full date is kept as typed");
    for bad in ["13/27", "00/27", "1/2/27", "2027-02-30", "12-27", "", "12/7", "ab/cd"] {
        assert!(parse_expiry(bad).is_err(), "{bad:?} must be rejected");
    }
    assert_eq!(last_day_of_month(2026, 1).unwrap().to_string(), "2026-01-31");
    assert!(last_day_of_month(2026, 13).is_err());
    // Local date rule: 20:00 UTC is already the next day in Karachi.
    assert_eq!(local_date("2026-12-31 20:00:00", "Asia/Karachi").unwrap(), "2027-01-01");
    assert_eq!(local_date("2026-12-31 18:59:59", "Asia/Karachi").unwrap(), "2026-12-31");
    assert!(local_date(T0, "Mars/Base").is_err());
}

// ------------------------------------------------------------------ normalization and duplicates

#[test]
fn normalization_cases() {
    assert_eq!(normalize("  Panadol   EXTRA "), "panadol extra");
    assert_eq!(normalize("Ｐａｎａｄｏｌ"), "panadol", "full-width folds under NFKC");
    assert_eq!(normalize("500ｍｇ"), "500mg");
    assert_eq!(normalize("Co-Amoxiclav"), "coamoxiclav", "punctuation is stripped");
    assert_eq!(normalize("Vit. C 1%/5ml"), "vit. c 1%/5ml", ". % / are kept");
    assert_eq!(normalize("Augmentin (BD)!"), "augmentin bd");
    assert_eq!(normalize("ﬁlgrastim"), "filgrastim", "ligature folds under NFKC");
    assert_eq!(normalize("Tab\tA\n B"), "tab a b");
    assert_ne!(normalize("Panadol"), normalize("Panadol CF"));
    let a = med("Panadol", "Paracetamol", "TABLET");
    let mut b = med("  PANADOL ", "paracetamol", "TABLET");
    b.strength = "500MG".into();
    assert_eq!(a.dedup_signature(), b.dedup_signature());
    assert_eq!(a.dedup_signature(), "panadol|paracetamol|500mg|TABLET|1x10|10|10");
    b.ea_per_strip = 12;
    assert_ne!(a.dedup_signature(), b.dedup_signature(), "pack size is part of identity");
}

#[test]
fn duplicate_is_hard_blocked_and_shows_existing_code() {
    let f = fx();
    let m = td::create(&f.ctx, &f.owner, &med("Panadol", "Paracetamol", "TABLET"), &[], &f.now()).unwrap();
    assert_eq!(m.product_code, "MED-0001");
    let mut again = med("panadol!", " PARACETAMOL ", "TABLET");
    again.strength = "500 mg".into(); // different spacing inside the word group is a different strength text
    again.strength = "500MG".into();
    match td::create(&f.ctx, &f.owner, &again, &[], &f.now()) {
        Err(CoreError::Duplicate { existing_code }) => assert_eq!(existing_code, "MED-0001"),
        other => panic!("expected duplicate block, got {other:?}"),
    }
    // A genuinely different pack is allowed and gets the next code.
    let mut other = med("Panadol", "Paracetamol", "TABLET");
    other.strips_per_box = 20;
    assert_eq!(
        td::create(&f.ctx, &f.owner, &other, &[], &f.now()).unwrap().product_code,
        "MED-0002"
    );
    // Editing into a duplicate is blocked too.
    let second = drug::get_medicine(&f.ctx.conn, 2).unwrap();
    let r = td::update(
        &f.ctx,
        &f.owner,
        2,
        second.entity_version,
        &med("Panadol", "Paracetamol", "TABLET"),
        &f.now(),
    );
    assert!(matches!(r, Err(CoreError::Duplicate { .. })));
    assert_eq!(count(&f, "SELECT count(*) FROM medicines"), 2);
}

#[test]
fn syrup_and_drops_require_ml_per_bottle() {
    let f = fx();
    let mut s = med("Calpol", "Paracetamol", "SYRUP");
    s.ml_per_bottle = 0;
    let e = td::create(&f.ctx, &f.owner, &s, &[], &f.now()).unwrap_err().to_string();
    assert!(e.contains("SYRUP requires ml per bottle"), "{e}");
    let mut d = med("Otosporin", "Polymyxin", "DROPS");
    d.ml_per_bottle = 0;
    assert!(td::create(&f.ctx, &f.owner, &d, &[], &f.now()).is_err());
    // The database CHECK backs this up even if Rust validation were bypassed.
    assert!(f
        .ctx
        .conn
        .execute(
            "INSERT INTO medicines(id, product_code, brand_name, generic_formula, dosage_form, dedup_signature, ml_per_bottle) VALUES (99,'MED-X','x','y','SYRUP','sig-x',0)",
            [],
        )
        .is_err());
    s.ml_per_bottle = 60;
    assert_eq!(td::create(&f.ctx, &f.owner, &s, &[], &f.now()).unwrap().input.ml_per_bottle, 60);
    let mut t = med("Brufen", "Ibuprofen", "TABLET");
    t.ml_per_bottle = 0;
    assert!(td::create(&f.ctx, &f.owner, &t, &[], &f.now()).is_ok(), "tablets need no ml");
}

#[test]
fn field_validation_lists_every_problem() {
    let mut m = med("", "", "PILL");
    m.storage_temp = "HOT".into();
    m.strips_per_box = 0;
    m.tax_bp = 10_001;
    let p = m.problems();
    assert!(p.len() >= 5, "{p:?}");
}

// ------------------------------------------------------------------ roles, barcodes, index, search

#[test]
fn every_td01_write_is_owner_only_in_rust() {
    let f = fx();
    let now = f.now();
    let c = &f.cashier;
    assert!(is_forbidden(td::create(&f.ctx, c, &med("A", "B", "TABLET"), &[], &now)));
    let m = td::create(&f.ctx, &f.owner, &med("A", "B", "TABLET"), &[], &now).unwrap();
    assert!(is_forbidden(td::update(&f.ctx, c, m.id, 1, &med("A", "C", "TABLET"), &now)));
    assert!(is_forbidden(td::set_active(&f.ctx, c, m.id, false, &now)));
    assert!(is_forbidden(td::add_barcode(
        &f.ctx,
        c,
        m.id,
        &NewBarcode {
            barcode: "12345678".into(),
            label: "UNIT".into()
        },
        &now
    )));
    assert!(is_forbidden(td::list_discounts(&f.ctx, c)));
    let d = DiscountInput {
        scope_type: "ITEM".into(),
        medicine_id: Some(m.id),
        target_value: String::new(),
        discount_bp: 500,
        is_active: true,
    };
    assert!(is_forbidden(td::save_discount(&f.ctx, c, "4321", &d, &now)));
    let k = KitInput {
        id: None,
        kit_name: "Flu".into(),
        items: vec![KitItem {
            medicine_id: m.id,
            qty_ea: 10,
        }],
        is_active: true,
    };
    assert!(is_forbidden(td::save_kit(&f.ctx, c, &k, &now)));
    let sp = SaltPair {
        id: 0,
        salt_a: "a".into(),
        salt_b: "b".into(),
        severity: "MODERATE".into(),
        warning_note: "n".into(),
    };
    assert!(is_forbidden(td::save_salt(&f.ctx, c, &sp, &now)));
    assert!(is_forbidden(td::import_template(c)));
    assert!(is_forbidden(td::import_preview(&f.ctx, c, "x.csv", b"Brand_Name\n", &now)));
    // Reads stay open to cashiers (the POS needs them); inactive items are hidden from them.
    assert_eq!(td::search(&f.ctx, c, "A", 10, true).unwrap().len(), 1);
    td::set_active(&f.ctx, &f.owner, m.id, false, &now).unwrap();
    assert!(
        td::search(&f.ctx, c, "A", 10, true).unwrap().is_empty(),
        "cashier cannot list inactive"
    );
    assert!(td::get(&f.ctx, c, m.id).is_err());
    assert_eq!(td::search(&f.ctx, &f.owner, "A", 10, true).unwrap().len(), 1);
}

#[test]
fn barcodes_unique_derived_multipliers_and_index_sync() {
    let f = fx();
    let now = f.now();
    let mut input = med("Panadol", "Paracetamol", "TABLET");
    input.strips_per_box = 3;
    let m = td::create(
        &f.ctx,
        &f.owner,
        &input,
        &[
            NewBarcode {
                barcode: "8961000000001".into(),
                label: "UNIT".into(),
            },
            NewBarcode {
                barcode: "8961000000002".into(),
                label: "BOX".into(),
            },
        ],
        &now,
    )
    .unwrap();
    assert_eq!(m.barcodes[1].pack_multiplier_ea, 30);
    let hit = td::lookup_barcode(&f.ctx.index, &f.cashier, "8961000000002").unwrap();
    assert_eq!((hit.medicine_id, hit.pack_multiplier_ea), (m.id, 30));
    // Same barcode on another medicine is refused.
    let other = td::create(&f.ctx, &f.owner, &med("Brufen", "Ibuprofen", "TABLET"), &[], &now).unwrap();
    let e = td::add_barcode(
        &f.ctx,
        &f.owner,
        other.id,
        &NewBarcode {
            barcode: "8961000000001".into(),
            label: "UNIT".into(),
        },
        &now,
    );
    assert!(e.unwrap_err().to_string().contains("MED-0001"));
    assert!(td::add_barcode(
        &f.ctx,
        &f.owner,
        other.id,
        &NewBarcode {
            barcode: "12 34".into(),
            label: "UNIT".into()
        },
        &now
    )
    .is_err());
    // Changing the pack recomputes BOX multipliers and the index follows.
    input.strips_per_box = 5;
    td::update(&f.ctx, &f.owner, m.id, m.entity_version, &input, &now).unwrap();
    assert_eq!(
        td::lookup_barcode(&f.ctx.index, &f.cashier, "8961000000002")
            .unwrap()
            .pack_multiplier_ea,
        50
    );
    // Stale version is refused (optimistic concurrency).
    assert!(td::update(&f.ctx, &f.owner, m.id, m.entity_version, &input, &now).is_err());
    // Deactivation drops the medicine from the index; removing a barcode too.
    let bid = drug::get_medicine(&f.ctx.conn, m.id).unwrap().barcodes[0].id;
    td::remove_barcode(&f.ctx, &f.owner, bid, &now).unwrap();
    assert!(td::lookup_barcode(&f.ctx.index, &f.cashier, "8961000000001").is_none());
    td::set_active(&f.ctx, &f.owner, m.id, false, &now).unwrap();
    assert!(td::lookup_barcode(&f.ctx.index, &f.cashier, "8961000000002").is_none());
    assert!(
        count(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type LIKE 'MEDICINE_%' OR event_type LIKE 'BARCODE_%'"
        ) >= 5
    );
}

#[test]
fn fts5_prefix_search() {
    let f = fx();
    let now = f.now();
    let mut a = med("Panadol Extra", "Paracetamol + Caffeine", "TABLET");
    a.rack_location = "R-12".into();
    td::create(
        &f.ctx,
        &f.owner,
        &a,
        &[NewBarcode {
            barcode: "8960000000099".into(),
            label: "UNIT".into(),
        }],
        &now,
    )
    .unwrap();
    td::create(
        &f.ctx,
        &f.owner,
        &med("Augmentin", "Amoxicillin + Clavulanate", "TABLET"),
        &[],
        &now,
    )
    .unwrap();
    let mut s = med("Amoxil", "Amoxicillin", "SYRUP");
    s.manufacturer = "Pfizer".into();
    td::create(&f.ctx, &f.owner, &s, &[], &now).unwrap();
    let names = |q: &str| -> Vec<String> {
        td::search(&f.ctx, &f.cashier, q, 20, false)
            .unwrap()
            .into_iter()
            .map(|h| h.brand_name)
            .collect()
    };
    assert_eq!(names("pan"), vec!["Panadol Extra"], "brand prefix");
    assert_eq!(names("pa ca"), vec!["Panadol Extra"], "every word must prefix-match");
    assert_eq!(names("amox").len(), 2, "generic prefix matches both");
    assert_eq!(names("pfiz"), vec!["Amoxil"], "manufacturer prefix");
    assert_eq!(names("MED-0002"), vec!["Augmentin"], "product code");
    assert_eq!(names("8960000000099"), vec!["Panadol Extra"], "exact barcode first");
    assert!(names("xyz").is_empty(), "no match");
    assert!(names("anadol").is_empty(), "infix is not a prefix");
    assert!(names("\"*) OR (").is_empty(), "FTS syntax is neutralised, no error");
    assert!(names("   ").is_empty());
    assert_eq!(drug::fts_prefix_query("Pan-adol 5"), Some("\"pan\"* \"adol\"* \"5\"*".into()));
}

// ------------------------------------------------------------------ discount matrix, kits, salts

#[test]
fn discount_precedence_item_brand_category_with_owner_pin() {
    let f = fx();
    let now = f.now();
    let m = td::create(&f.ctx, &f.owner, &med("Panadol", "Paracetamol", "TABLET"), &[], &now).unwrap();
    let rule = |scope: &str, mid: Option<i64>, target: &str, bp: i64| DiscountInput {
        scope_type: scope.into(),
        medicine_id: mid,
        target_value: target.into(),
        discount_bp: bp,
        is_active: true,
    };
    assert!(td::resolve_discount(&f.ctx, &f.cashier, m.id).unwrap().is_none());
    td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &rule("CATEGORY", None, "TABLET", 300), &now).unwrap();
    assert_eq!(td::resolve_discount(&f.ctx, &f.cashier, m.id).unwrap().unwrap().discount_bp, 300);
    td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &rule("BRAND", None, "  gsk ", 500), &now).unwrap();
    assert_eq!(td::resolve_discount(&f.ctx, &f.cashier, m.id).unwrap().unwrap().scope_type, "BRAND");
    td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &rule("ITEM", Some(m.id), "", 1000), &now).unwrap();
    let d = td::resolve_discount(&f.ctx, &f.cashier, m.id).unwrap().unwrap();
    assert_eq!(
        (d.scope_type.as_str(), d.discount_bp),
        ("ITEM", 1000),
        "most specific wins, no stacking"
    );
    // Re-saving updates in place; inactive falls back to the next scope.
    let mut off = rule("ITEM", Some(m.id), "", 1000);
    off.is_active = false;
    td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &off, &now).unwrap();
    assert_eq!(td::resolve_discount(&f.ctx, &f.cashier, m.id).unwrap().unwrap().scope_type, "BRAND");
    assert_eq!(td::list_discounts(&f.ctx, &f.owner).unwrap().len(), 3);
    // Wrong PIN: nothing saved, failure counted and audited.
    assert!(td::save_discount(&f.ctx, &f.owner, "000000", &rule("CATEGORY", None, "SYRUP", 100), &now).is_err());
    assert_eq!(td::list_discounts(&f.ctx, &f.owner).unwrap().len(), 3);
    assert_eq!(count(&f, "SELECT failed_attempts FROM users WHERE username = 'owner'"), 1);
    assert!(td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &rule("CATEGORY", None, "PILL", 100), &now).is_err());
    assert!(td::save_discount(&f.ctx, &f.owner, OWNER_PIN, &rule("ITEM", Some(m.id), "", 10_001), &now).is_err());
    assert_eq!(
        count(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'DISCOUNT_RULE_SAVED'"),
        4
    );
    assert_eq!(count(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL'"), 4);
}

#[test]
fn kits_expand_and_validate() {
    let f = fx();
    let now = f.now();
    let a = td::create(&f.ctx, &f.owner, &med("Panadol", "Paracetamol", "TABLET"), &[], &now).unwrap();
    let b = td::create(&f.ctx, &f.owner, &med("Brufen", "Ibuprofen", "TABLET"), &[], &now).unwrap();
    let mut k = KitInput {
        id: None,
        kit_name: "Fever Kit".into(),
        items: vec![
            KitItem {
                medicine_id: a.id,
                qty_ea: 10,
            },
            KitItem {
                medicine_id: b.id,
                qty_ea: 6,
            },
        ],
        is_active: true,
    };
    let kit = td::save_kit(&f.ctx, &f.owner, &k, &now).unwrap();
    assert_eq!(kit.kit_code, "KIT-0001");
    assert_eq!(td::expand_kit(&f.ctx, &f.cashier, "kit-0001").unwrap().len(), 2);
    k.id = Some(kit.id);
    k.items = vec![KitItem {
        medicine_id: a.id,
        qty_ea: 20,
    }];
    assert_eq!(
        td::save_kit(&f.ctx, &f.owner, &k, &now).unwrap().items,
        vec![KitItem {
            medicine_id: a.id,
            qty_ea: 20
        }]
    );
    k.items = vec![
        KitItem {
            medicine_id: a.id,
            qty_ea: 1,
        },
        KitItem {
            medicine_id: a.id,
            qty_ea: 2,
        },
    ];
    assert!(td::save_kit(&f.ctx, &f.owner, &k, &now).is_err(), "duplicate medicine");
    k.items = vec![KitItem {
        medicine_id: a.id,
        qty_ea: 0,
    }];
    assert!(td::save_kit(&f.ctx, &f.owner, &k, &now).is_err(), "zero qty");
    k.items = vec![];
    assert!(td::save_kit(&f.ctx, &f.owner, &k, &now).is_err(), "empty kit");
    k.is_active = false;
    k.items = vec![KitItem {
        medicine_id: a.id,
        qty_ea: 5,
    }];
    td::save_kit(&f.ctx, &f.owner, &k, &now).unwrap();
    assert!(
        td::expand_kit(&f.ctx, &f.cashier, "KIT-0001").is_err(),
        "inactive kits do not expand"
    );
}

#[test]
fn salt_pairs_are_ordered_lowercase_and_advise_across_medicines() {
    let f = fx();
    let now = f.now();
    let pair = SaltPair {
        id: 0,
        salt_a: "  Warfarin ".into(),
        salt_b: "Aspirin".into(),
        severity: "SEVERE".into(),
        warning_note: "Bleeding risk".into(),
    };
    let saved = td::save_salt(&f.ctx, &f.owner, &pair, &now).unwrap();
    assert_eq!((saved.salt_a.as_str(), saved.salt_b.as_str()), ("aspirin", "warfarin"));
    let mut same = pair.clone();
    same.warning_note = "Updated".into();
    td::save_salt(&f.ctx, &f.owner, &same, &now).unwrap();
    assert_eq!(td::list_salts(&f.ctx, &f.cashier).unwrap().len(), 1, "re-saving updates");
    let mut bad = pair.clone();
    bad.salt_b = "WARFARIN".into();
    assert!(td::save_salt(&f.ctx, &f.owner, &bad, &now).is_err(), "same salt twice");
    assert_eq!(
        formula_salts("Aspirin + Clopidogrel/ Warfarin"),
        ["aspirin", "clopidogrel", "warfarin"].iter().map(|s| s.to_string()).collect()
    );
    let w = td::create(&f.ctx, &f.owner, &med("Coumadin", "Warfarin", "TABLET"), &[], &now).unwrap();
    let a = td::create(&f.ctx, &f.owner, &med("Disprin", "Aspirin", "TABLET"), &[], &now).unwrap();
    let combo = td::create(&f.ctx, &f.owner, &med("Combo", "Aspirin + Warfarin", "TABLET"), &[], &now).unwrap();
    assert_eq!(td::salt_advisories(&f.ctx, &f.cashier, &[w.id, a.id]).unwrap().len(), 1);
    assert!(td::salt_advisories(&f.ctx, &f.cashier, &[w.id]).unwrap().is_empty());
    assert!(
        td::salt_advisories(&f.ctx, &f.cashier, &[combo.id]).unwrap().is_empty(),
        "a combination is not flagged against itself"
    );
    td::remove_salt(&f.ctx, &f.owner, saved.id, &now).unwrap();
    assert!(td::salt_advisories(&f.ctx, &f.cashier, &[w.id, a.id]).unwrap().is_empty());
}

// ------------------------------------------------------------------ importer and GRN-OPENING

const HEADER: &str = "Brand_Name,Generic_Formula,Strength,Company,Dosage_Form,Pack_Label,Storage_Temp,Strips_Per_Box,EA_Per_Strip,Ml_Per_Bottle,Rack_Location,Min_Stock_EA,Tax_Percent,Controlled_Drug,Barcode_1D,Default_Supplier,Opening_Batch,Opening_Expiry,Opening_Qty_EA,Opening_Cost_PKR,Opening_MRP_PKR";

fn csv(rows: &[&str]) -> Vec<u8> {
    let mut s = String::from("\u{feff}");
    s.push_str(HEADER);
    for r in rows {
        s.push_str("\r\n");
        s.push_str(r);
    }
    s.into_bytes()
}

const GOOD: &[&str] = &[
    "Panadol,Paracetamol,500mg,GSK,TABLET,1x10,ROOM_15_25C,10,10,0,A-01,20,0,N,8961234567890,,B2401,12/27,100,1.505,2.20",
    "Calpol,Paracetamol,120mg/5ml,GSK,syrup,60ml,,1,1,60,S-01,5,17.5,N,,,C77,2028-03-15,12,85,120",
    "Rivotril,Clonazepam,2mg,Roche,TABLET,1x10,ROOM_15_25C,3,10,0,N-01,10,0,Y,,,R1,06/27,30,4,6.5",
    "Surgical Gloves,Latex,M,Generic,SURGICAL,1x100,,1,100,0,G-1,0,0,N,,,,,,,",
];

#[test]
fn importer_template_has_every_column() {
    let t = importer::template_csv();
    assert!(t.starts_with(HEADER));
    let tbl = importer::read_table("t.csv", t.as_bytes()).unwrap();
    assert_eq!(tbl.headers.len(), 21);
    assert_eq!(tbl.rows.len(), 1);
}

#[test]
fn importer_preview_marks_red_and_green_rows() {
    let f = fx();
    let now = f.now();
    td::create(
        &f.ctx,
        &f.owner,
        &med("Existing", "Thing", "TABLET"),
        &[NewBarcode {
            barcode: "8960000000001".into(),
            label: "UNIT".into(),
        }],
        &now,
    )
    .unwrap();
    let bytes = csv(&[
        GOOD[0],
        "PANADOL,paracetamol,500MG,GSK,TABLET,1x10,,10,10,0,,20,0,N,,,,,,,", // dup of row 2 in file
        "Existing,Thing,500mg,GSK,TABLET,1x10,,10,10,0,,20,0,N,,,,,,,",      // dup vs DB
        "Syr,Para,1,X,SYRUP,60ml,,1,1,0,,0,0,N,,,,,,,",                      // syrup needs ml
        "Bad,Enum,1,X,PILL,1x1,WARM,1,1,0,,0,0,N,,,,,,,",                    // enums
        "Old,Batch,1,X,TABLET,1x1,,1,1,0,,0,0,N,,,OLD,01/26,5,1,2",          // expired opening
        "Part,Open,1,X,TABLET,1x1,,1,1,0,,0,0,N,,,P1,,5,,",                  // partial opening columns
        "Money,Bad,1,X,TABLET,1x1,,1,1,0,,0,0,N,,,M1,12/27,5,\"1,000\",2",   // comma money
        "Barc,Used,1,X,TABLET,1x1,,1,1,0,,0,0,N,8960000000001,,,,,,",        // barcode used in DB
        "Frac,Qty,1,X,TABLET,1x1,,1.5,1,0,,0,0,N,,,,,,,",                    // fractional pack
        "Sup,Missing,1,X,TABLET,1x1,,1,1,0,,0,0,N,,NoSuchSupplier,,,,,",     // unknown supplier
        "Ctl,Bad,1,X,TABLET,1x1,,1,1,0,,0,0,MAYBE,,,,,,,",                   // Y/N
    ]);
    let pv = td::import_preview(&f.ctx, &f.owner, "file.csv", &bytes, &now).unwrap();
    assert_eq!(pv.total_rows, 12);
    assert_eq!(pv.valid_rows, 1);
    assert!(!pv.can_import);
    let errs = |row: usize| pv.rows.iter().find(|r| r.row_no == row).unwrap().errors.join(" | ");
    assert!(pv.rows.iter().find(|r| r.row_no == 2).unwrap().ok);
    assert!(errs(3).contains("duplicate of row 2"), "{}", errs(3));
    assert!(errs(4).contains("already exists as MED-0001"));
    assert!(errs(5).contains("SYRUP requires ml per bottle"));
    assert!(errs(6).contains("dosage form") && errs(6).contains("storage"));
    assert!(errs(7).contains("already expired"));
    assert!(errs(8).contains("opening stock needs all of"));
    assert!(errs(9).contains("Opening_Cost_PKR"));
    assert!(errs(10).contains("already used by MED-0001"));
    assert!(errs(11).contains("whole number"));
    assert!(errs(12).contains("not found"));
    assert!(errs(13).contains("Y or N"));
    // File-level problems.
    let pv = td::import_preview(&f.ctx, &f.owner, "f.csv", b"Brand_Name,Colour\nA,red\n", &now).unwrap();
    assert!(pv.file_errors.iter().any(|e| e.contains("unknown column")));
    assert!(pv.file_errors.iter().any(|e| e.contains("Dosage_Form is missing")));
    assert!(td::import_preview(&f.ctx, &f.owner, "f.pdf", b"x", &now).is_err());
    assert!(td::import_preview(&f.ctx, &f.owner, "f.csv", b"", &now).is_err());
    // Preview never writes.
    assert_eq!(count(&f, "SELECT count(*) FROM medicines"), 1);
}

#[test]
fn importer_commit_creates_medicines_and_one_chained_grn_opening() {
    let f = fx();
    let now = f.now();
    let bytes = csv(GOOD);
    let pv = td::import_preview(&f.ctx, &f.owner, "good.csv", &bytes, &now).unwrap();
    assert!(pv.can_import, "{:?}", pv.rows);
    assert_eq!(pv.opening_rows, 3);
    // 100*151 + 12*8500 + 30*400 = 15100 + 102000 + 12000
    assert_eq!(pv.opening_cost_paisa, 129_100);
    let mut ctx = f.ctx;
    let r = td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "good.csv", &bytes, &pv.file_digest, &now).unwrap();
    assert_eq!(r.medicines_created, 4);
    assert_eq!(r.opening_batches, 3);
    assert_eq!(r.grn_number.as_deref(), Some("GRN-OPENING-000001"));
    let c = &ctx.conn;
    let q = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        q("SELECT count(*) FROM purchase_orders WHERE po_type = 'OPENING_IMPORT' AND status = 'COMPLETED_LOCKED'"),
        1
    );
    assert_eq!(
        q("SELECT count(*) FROM grns g JOIN suppliers s ON s.id = g.supplier_id WHERE s.supplier_code = 'SYS-OPENING'"),
        1
    );
    assert_eq!(q("SELECT total_cost_paisa FROM grns"), 129_100);
    assert_eq!(
        q("SELECT count(*) FROM stock_movements WHERE movement_type = 'OPENING_IN' AND ref_type = 'GRN-OPENING'"),
        3
    );
    assert_eq!(q("SELECT count(*) FROM stock_batches WHERE is_foc = 0"), 3);
    assert_eq!(
        q("SELECT count(*) FROM v_stock_discrepancies"),
        0,
        "movement sums equal the batch cache"
    );
    assert_eq!(q("SELECT SUM(remaining_ea) FROM stock_batches"), 142);
    assert_eq!(
        q("SELECT cost_per_ea_paisa FROM stock_batches WHERE batch_number = 'B2401'"),
        151,
        "1.505 PKR rounds half up"
    );
    let exp: String = c
        .query_row("SELECT expiry_date FROM stock_batches WHERE batch_number = 'B2401'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(exp, "2027-12-31", "MM/YY stored as last day of month");
    assert_eq!(q("SELECT tax_bp FROM medicines WHERE brand_name = 'Calpol'"), 1750);
    assert_eq!(
        q("SELECT count(*) FROM narcotics_register WHERE entry_type = 'RECEIPT' AND qty_in_ea = 30"),
        1,
        "controlled drug receipt"
    );
    assert_eq!(q("SELECT count(*) FROM medicine_barcodes"), 1);
    assert_eq!(ctx.index.lookup_barcode("8961234567890").map(|v| v.1), Some(1), "index reloaded");
    assert_eq!(q("SELECT count(*) FROM audit_log WHERE event_type = 'BULK_IMPORT_COMMITTED'"), 1);
    let reports = chain::verify_all(c, &ctx.env.chain_key).unwrap();
    assert!(
        chain::is_healthy(&reports),
        "{:?}",
        reports.iter().filter(|r| !r.ok()).collect::<Vec<_>>()
    );
    // Re-importing the same file is now all duplicates.
    let pv2 = td::import_preview(&ctx, &f.owner, "good.csv", &bytes, &now).unwrap();
    assert_eq!(pv2.valid_rows, 0);
}

#[test]
fn importer_reads_xlsx_numbers_and_dates_exactly() {
    let f = fx();
    let now = f.now();
    let bytes = include_bytes!("../tests/fixtures/import_sample.xlsx");
    let pv = td::import_preview(&f.ctx, &f.owner, "sample.xlsx", bytes, &now).unwrap();
    assert!(pv.can_import, "{:?} {:?}", pv.file_errors, pv.rows);
    // 60 * 115 (1.15 PKR) + 12 * 8500
    assert_eq!(pv.opening_cost_paisa, 108_900);
    let mut ctx = f.ctx;
    td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "sample.xlsx", bytes, &pv.file_digest, &now).unwrap();
    let c = &ctx.conn;
    let row = |b: &str| -> (i64, i64, String) {
        c.query_row(
            "SELECT cost_per_ea_paisa, mrp_per_ea_paisa, expiry_date FROM stock_batches WHERE batch_number = ?1",
            params![b],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    assert_eq!(
        row("XL1"),
        (115, 201, "2028-02-29".into()),
        "Excel float 1.15 -> 115 paisa, 2.005 -> 201, real date cell"
    );
    assert_eq!(row("XL2").2, "2028-02-29", "02/28 text -> leap-year month end");
    let tax: i64 = c
        .query_row("SELECT tax_bp FROM medicines WHERE brand_name = 'Brufen'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tax, 1750);
}

#[test]
fn importer_commit_is_all_or_nothing() {
    let f = fx();
    let now = f.now();
    let audit_before = count(&f, "SELECT count(*) FROM audit_log");
    let seq_before = count(&f, "SELECT COALESCE(SUM(next_seq), 0) FROM doc_sequences");
    let bytes = csv(GOOD);
    let pv = td::import_preview(&f.ctx, &f.owner, "good.csv", &bytes, &now).unwrap();
    let mut ctx = f.ctx;
    // 1) A red row refuses the whole file.
    let mixed = csv(&[GOOD[0], "Syr,Para,1,X,SYRUP,60ml,,1,1,0,,0,0,N,,,,,,,"]);
    let pvm = td::import_preview(&ctx, &f.owner, "m.csv", &mixed, &now).unwrap();
    assert!(td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "m.csv", &mixed, &pvm.file_digest, &now).is_err());
    // 2) A file changed after preview is refused.
    assert!(td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "good.csv", &mixed, &pv.file_digest, &now).is_err());
    // 3) Wrong Owner PIN: refused, but the failed attempt is kept.
    assert!(td::import_commit(&mut ctx, &f.owner, "999999", "good.csv", &bytes, &pv.file_digest, &now).is_err());
    let fails: i64 = ctx
        .conn
        .query_row("SELECT failed_attempts FROM users WHERE username = 'owner'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fails, 1);
    // 4) A failure deep inside the posting (last stock movement) rolls back EVERYTHING written before it.
    ctx.conn
        .execute_batch(
            "CREATE TEMP TRIGGER fail_third_move BEFORE INSERT ON stock_movements WHEN (SELECT count(*) FROM stock_movements) >= 2
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    let e = td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "good.csv", &bytes, &pv.file_digest, &now).unwrap_err();
    assert!(e.to_string().contains("injected failure"), "{e}");
    let q = |sql: &str| -> i64 { ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    for t in [
        "medicines",
        "medicine_barcodes",
        "purchase_orders",
        "po_items",
        "grns",
        "grn_items",
        "stock_batches",
        "stock_movements",
        "narcotics_register",
    ] {
        assert_eq!(q(&format!("SELECT count(*) FROM {t}")), 0, "{t} must be rolled back");
    }
    assert_eq!(
        q("SELECT COALESCE(SUM(next_seq), 0) FROM doc_sequences"),
        seq_before,
        "document numbers rolled back"
    );
    assert_eq!(q("SELECT count(*) FROM audit_log WHERE event_type = 'BULK_IMPORT_COMMITTED'"), 0);
    // Only the PIN audit rows (1 failure + 1 approval) survived; the chain is still intact.
    assert_eq!(q("SELECT count(*) FROM audit_log") - audit_before, 2);
    assert!(chain::is_healthy(&chain::verify_all(&ctx.conn, &ctx.env.chain_key).unwrap()));
    // After removing the fault the same file imports cleanly.
    ctx.conn.execute_batch("DROP TRIGGER fail_third_move;").unwrap();
    td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "good.csv", &bytes, &pv.file_digest, &now).unwrap();
    let q = |sql: &str| -> i64 { ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(q("SELECT count(*) FROM medicines"), 4);
    assert_eq!(
        q("SELECT product_code = 'MED-0001' FROM medicines ORDER BY id LIMIT 1"),
        1,
        "no gaps from the rolled-back attempt"
    );
}

#[test]
fn opening_grn_tamper_is_detected_by_the_chain() {
    let f = fx();
    let now = f.now();
    let bytes = csv(GOOD);
    let pv = td::import_preview(&f.ctx, &f.owner, "good.csv", &bytes, &now).unwrap();
    let mut ctx = f.ctx;
    td::import_commit(&mut ctx, &f.owner, OWNER_PIN, "good.csv", &bytes, &pv.file_digest, &now).unwrap();
    let c = &ctx.conn;
    // Line tampering (bypassing the immutability trigger) is caught by the header's items digest.
    c.execute_batch(
        "DROP TRIGGER imm_grni_upd; UPDATE grn_items SET received_ea = received_ea + 1 WHERE id = (SELECT MIN(id) FROM grn_items);",
    )
    .unwrap();
    let r = chain::verify_chain(c, &ctx.env.chain_key, 1, "C1", "grns").unwrap();
    assert!(r.issues.contains(&ChainIssue::ItemsDigestMismatch { seq: 1 }), "{:?}", r.issues);
    // Movement tampering is caught by the stock_movements chain.
    c.execute_batch("DROP TRIGGER imm_move_upd; UPDATE stock_movements SET qty_ea = 999 WHERE chain_seq = 2;")
        .unwrap();
    let r = chain::verify_chain(c, &ctx.env.chain_key, 1, "C1", "stock_movements").unwrap();
    assert!(r.issues.contains(&ChainIssue::RowHashMismatch { seq: 2 }), "{:?}", r.issues);
    // And the cache now disagrees with the movements.
    let n: i64 = c.query_row("SELECT count(*) FROM v_stock_discrepancies", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
}

#[test]
fn writes_are_refused_while_posting_is_blocked() {
    let mut f = fx();
    f.ctx.clock_state = crate::clock::ClockState::Locked;
    let r = td::create(&f.ctx, &f.owner, &med("A", "B", "TABLET"), &[], &f.now());
    assert!(matches!(r, Err(CoreError::PostingBlocked(_))));
    assert!(td::search(&f.ctx, &f.owner, "a", 5, false).is_ok(), "reads still work");
}

#[test]
fn master_data_only_on_primary_counter() {
    let f = fx();
    f.ctx
        .conn
        .execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name) VALUES (2, 'C2', 'M2', 'Second')",
            [],
        )
        .unwrap();
    let env2 = crate::audit::Env {
        chain_key: crate::chain::ChainKey::derive(&[9u8; 32]),
        counter_id: 2,
        counter_code: "C2".into(),
    };
    let e = drug::create_medicine(&f.ctx.conn, &env2, f.owner.id, &med("A", "B", "TABLET"), &[], &f.now()).unwrap_err();
    assert!(e.to_string().contains("primary counter"));
    let _ = params![1];
}

/// Performance target (Blueprint 0): search keystroke to results <= 50 ms p95 at 50,000 SKUs.
/// Run with `cargo test -- --ignored perf_` on a reference machine.
#[test]
#[ignore = "performance: run on a reference machine, not on shared CI"]
fn perf_fts_prefix_search_50k_skus() {
    let mut c = crate::db::open_in_memory(&[5u8; 32]).unwrap();
    crate::migrations::run(&mut c, &|| Ok(())).unwrap();
    let tx = c.transaction().unwrap();
    for i in 1..=50_000i64 {
        tx.execute(
            "INSERT INTO medicines(id, product_code, brand_name, generic_formula, manufacturer, dedup_signature) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![i, format!("MED-{i:05}"), format!("Brand{} Forte", i % 7919), format!("Salt{} + Salt{}", i % 997, i % 31), format!("Maker{}", i % 211), format!("sig{i}")],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let queries = ["bra", "brand12", "salt9 sal", "maker1", "med-0", "for", "salt99", "brand7 for"];
    let mut times = Vec::new();
    for round in 0..25 {
        for q in queries {
            let t = std::time::Instant::now();
            let _ = drug::search_medicines(&c, &format!("{q}{}", round % 3), 50, false).unwrap();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let p95 = times[(times.len() * 95) / 100];
    assert!(p95 <= 50.0, "search p95 {p95:.2} ms");
    println!("search p95 {p95:.2} ms over {} queries", times.len());
}
