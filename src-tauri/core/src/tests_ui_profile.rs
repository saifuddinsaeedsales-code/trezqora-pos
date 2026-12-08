//! Pharmacy profile: Owner-only with PIN, validated, audit-logged, and the only branding on a customer bill.
use crate::pos;
use crate::tests_stage2::{fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::tv::{self, PharmacyProfile};

fn profile() -> PharmacyProfile {
    PharmacyProfile {
        name: "Test Care Pharmacy and Medical Store Branch".into(),
        tagline: "Clifton branch".into(),
        address: "Shop 1, Test Road, Karachi".into(),
        phone: "021-0000000".into(),
        drug_license_no: "TEST-LIC-1".into(),
        ntn_strn: "TEST-NTN-1".into(),
        footer: "Thank you".into(),
    }
}

#[test]
fn profile_is_owner_pin_only_validated_and_audited() {
    let f = fx();
    let before = tv::get_profile(&f.ctx).unwrap();
    let cashier = staff(&f, "counter", r#"{"pos_sale":true}"#);
    assert!(tv::set_profile(&f.ctx, &cashier, "5678", &profile(), &f.now()).is_err());
    assert!(tv::set_profile(&f.ctx, &f.owner, "000000", &profile(), &f.now()).is_err());
    for bad in [
        PharmacyProfile {
            name: "  ".into(),
            ..profile()
        },
        PharmacyProfile {
            address: "two\nlines".into(),
            ..profile()
        },
        PharmacyProfile {
            footer: "x".repeat(201),
            ..profile()
        },
        PharmacyProfile {
            name: "\u{0634}".into(),
            ..profile()
        },
    ] {
        assert!(tv::set_profile(&f.ctx, &f.owner, OWNER_PIN, &bad, &f.now()).is_err());
    }
    assert_eq!(tv::get_profile(&f.ctx).unwrap(), before);
    let saved = tv::set_profile(&f.ctx, &f.owner, OWNER_PIN, &profile(), &f.now()).unwrap();
    assert_eq!(saved, profile());
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'PHARMACY_PROFILE_SET'"), 1);
}

#[test]
fn customer_bill_carries_the_pharmacy_and_never_the_product_name() {
    let f = fx();
    tv::set_profile(&f.ctx, &f.owner, OWNER_PIN, &profile(), &f.now()).unwrap();
    f.ctx
        .conn
        .execute("UPDATE app_settings SET paper_width_mm = 58 WHERE id = 1", [])
        .unwrap();
    let mid = medicine(&f, "Plainol", "TABLET", 0, false);
    stock(&f, mid, &[("B1", "12/99", 100, 0, 100, 200)]);
    open(&f, &f.owner);
    let sold = sell(&f, &f.owner, sale(vec![line(mid, 2)])).unwrap();
    let r = pos::receipt_for(&f.ctx, &f.owner, &sold.invoice_number, true, &f.now()).unwrap();
    let text: Vec<&str> = r.lines.iter().map(|l| l.text.as_str()).collect();
    let all = text.join(" ");
    for want in [
        "Test Care Pharmacy",
        "Store Branch",
        "Shop 1, Test Road",
        "021-0000000",
        "DRAP Lic: TEST-LIC-1",
        "NTN/STRN: TEST-NTN-1",
        "Clifton branch",
        "Thank you",
        "Plainol",
        "TOTAL PKR",
    ] {
        assert!(all.contains(want), "missing {want}: {all}");
    }
    assert!(!all.to_uppercase().contains("TREZQORA"));
    assert!(text.iter().all(|l| l.len() <= 32), "{text:?}");
}
