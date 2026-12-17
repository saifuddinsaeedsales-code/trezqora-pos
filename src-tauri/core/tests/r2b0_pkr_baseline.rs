//! R2-B patch B0: the PKR safety net, written BEFORE any currency work (tests and test data only; no production file).
//!
//! 1. GOLDEN: today's PKR behaviour (rounding, tax, refunds, formatting, a full sale + receipt + return + sales report, in
//!    both tax modes) is written to `testdata/pkr_golden.txt`. The test FAILS if that file is missing or different, so every
//!    later R2-B / R2-C patch must leave PKR byte-for-byte identical, or say loudly why not.
//!    Generate it ONCE on `main` (Linux / Codespaces) with this single command:
//!
//!    `cd src-tauri && R2B_WRITE_GOLDEN=1 cargo test -p trezqora-core --test r2b0_pkr_baseline r2b0_pkr_golden_file`
//!
//!    then commit `src-tauri/core/testdata/pkr_golden.txt`. (PowerShell: `$env:R2B_WRITE_GOLDEN=1; cargo test ...`.)
//! 2. PROPERTIES: always-on invariants of the PKR money maths (integer paisa, whole-rupee rounding, half-up division).
//! 3. TARGETS: what R2-B4 / C2 / R2-C4 must make true. The R2-B4 / R2-C4 ones are `#[ignore]` with the reason (those
//!    gates are ON HOLD) and are expected to FAIL today; the C2 one runs always since F5 built the check. Run them with `cargo test -p trezqora-core --test r2b0_pkr_baseline -- --ignored`.
//!
//! Synthetic data only. Public API only, so it cannot touch production code.
use ed25519_dalek::{Signer, SigningKey};
use rusqlite::params;
use std::fmt::Write as _;
use std::path::PathBuf;
use trezqora_core::app::{self, AppPaths, CoreContext, SetupInput};
use trezqora_core::auth::{self, AuthUser};
use trezqora_core::custret::{self, line_refund, CustomerReturnInput, ReturnLine};
use trezqora_core::drug::MedicineInput;
use trezqora_core::grn::{self, GrnInput, LineInput};
use trezqora_core::license::LicensePayload;
use trezqora_core::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use trezqora_core::money::{div_half_up, format_paisa, parse_percent_to_bp, parse_pkr_to_paisa, rupee_rounding_diff};
use trezqora_core::po::{self, PoInput, PoLineInput};
use trezqora_core::pos::{self, price_row, PaymentInput, SaleInput, SaleLineInput};
use trezqora_core::reports;
use trezqora_core::suppliers::{self, SupplierInput};
use trezqora_core::util::{Clock, FixedClock};
use trezqora_core::{shift, signed, td};

const T0: &str = "2026-12-07 10:00:00";
const OWNER_PIN: &str = "123456";

// ------------------------------------------------------------------ fixture (a copy of the in-crate one, public API only)

struct Shop {
    _dir: tempfile::TempDir,
    paths: AppPaths,
    ctx: CoreContext,
    clock: FixedClock,
    owner: AuthUser,
    pk: ed25519_dalek::VerifyingKey,
}

fn probe() -> FixedProbe {
    FixedProbe(MachineParts {
        board: Some("BOARD-B0-1111".into()),
        cpu: Some("CPU-B0-2222".into()),
        disk: Some("DISK-B0-3333".into()),
    })
}

/// A fresh shop. `ent` = None gives a legacy licence (no `ent` block); Some(json) signs that block with a DUMMY key.
fn shop_with(ent: Option<serde_json::Value>) -> Result<Shop, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().to_path_buf();
    let paths = AppPaths {
        data_dir: root.join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join("fallback"),
    };
    let sk = SigningKey::from_bytes(&[7u8; 32]); // a fixed DUMMY test seed, not a real key
    let pk = sk.verifying_key();
    let probe = probe();
    let machine = MachineId::from_parts(&probe.probe());
    let payload = LicensePayload {
        v: 1,
        license_id: "LIC-B0".into(),
        customer: "Test".into(),
        machine_id: machine.to_string(),
        plan: "SINGLE".into(),
        max_counters: 1,
        issued_at: "2026-12-01".into(),
        expiry_date: "2027-12-07".into(),
    };
    // The `vendor` module is compiled only for unit tests / the keygen feature, so this integration test signs the
    // payload itself (same format as `vendor::issue_license_with_ent`) with the dummy key above.
    let mut body = serde_json::to_value(&payload).map_err(|e| e.to_string())?;
    if let Some(e) = &ent {
        body.as_object_mut()
            .ok_or("payload is not an object")?
            .insert("ent".into(), e.clone());
    }
    let bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let key = signed::encode(&bytes, &sk.sign(&bytes).to_bytes());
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
    let (ctx, _) = app::first_time_setup(&paths, &input, &probe, &pk, &clock).map_err(|e| e.to_string())?;
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, T0).map_err(|e| e.to_string())?;
    Ok(Shop {
        _dir: dir,
        paths,
        ctx,
        clock,
        owner,
        pk,
    })
}

fn shop() -> Shop {
    shop_with(None).expect("legacy shop")
}

fn medicine(s: &Shop, brand: &str, tax_bp: i64) -> i64 {
    let m = MedicineInput {
        brand_name: brand.into(),
        generic_formula: format!("{brand} salt"),
        strength: "500mg".into(),
        manufacturer: "GSK".into(),
        dosage_form: "TABLET".into(),
        storage_temp: "ROOM_15_25C".into(),
        pack_label: "1x10".into(),
        strips_per_box: 10,
        ea_per_strip: 10,
        ml_per_bottle: 0,
        rack_location: "A-01".into(),
        default_supplier_id: None,
        min_stock_ea: 20,
        tax_bp,
        is_controlled_drug: false,
    };
    td::create(&s.ctx, &s.owner, &m, &[], &s.clock.now_utc()).unwrap().id
}

/// One paid batch (batch, expiry MM/YY, qty, cost, mrp) through a real PO and GRN.
fn stock(s: &Shop, mid: i64, batch: &str, qty: i64, cost: i64, mrp: i64) {
    let now = s.clock.now_utc();
    let sup = match s
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Dist'", [], |r| r.get::<_, i64>(0))
    {
        Ok(id) => id,
        Err(_) => {
            suppliers::create(
                &s.ctx,
                &s.owner,
                &SupplierInput {
                    name: "Dist".into(),
                    whatsapp_phone: "03001234567".into(),
                    address: String::new(),
                    is_active: true,
                },
                &now,
            )
            .unwrap()
            .id
        }
    };
    let d = po::create_draft(
        &s.ctx,
        &s.owner,
        &PoInput {
            supplier_id: sup,
            items: vec![PoLineInput {
                medicine_id: mid,
                ordered_ea: qty,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: cost,
            }],
        },
        &now,
    )
    .unwrap();
    let p = po::approve(&s.ctx, &s.owner, OWNER_PIN, d.id, &now).unwrap();
    grn::post(
        &s.ctx,
        &s.owner,
        &GrnInput {
            po_id: p.id,
            // EA-10: a supplier invoice number is required and unique per supplier; one GRN per PO here.
            supplier_invoice_no: format!("PKR-SI-{}", p.id),
            lines: vec![LineInput {
                po_item_id: p.items[0].id,
                batch_number: batch.into(),
                expiry: "12/29".into(),
                drap_serial: String::new(),
                received_ea: qty,
                received_foc_ea: 0,
                cost_per_ea_paisa: cost,
                mrp_per_ea_paisa: mrp,
            }],
        },
        &now,
    )
    .unwrap();
}

fn line(mid: i64, qty: i64) -> SaleLineInput {
    SaleLineInput {
        medicine_id: mid,
        qty_ea: qty,
        dose_pattern: String::new(),
        duration_code: String::new(),
        verify: vec![],
    }
}

// ------------------------------------------------------------------ golden text

fn pricing_grid(out: &mut String) {
    out.push_str(
        "## price_row(mrp, qty, discount_bp, tax_bp, inclusive) -> gross, discount, tax, included, total | rounding diff of total\n",
    );
    for mrp in [1, 49, 50, 99, 100, 101, 1234, 4567, 99_999] {
        for qty in [1, 3, 7] {
            for disc in [0, 500, 1250, 3333] {
                for tax in [0, 1700, 1800] {
                    for incl in [true, false] {
                        let (g, d, t, i, tot) = price_row(mrp, qty, disc, tax, incl).unwrap();
                        let _ = writeln!(
                            out,
                            "{mrp} {qty} {disc} {tax} {} -> {g} {d} {t} {i} {tot} | {}",
                            u8::from(incl),
                            rupee_rounding_diff(tot)
                        );
                    }
                }
            }
        }
    }
}

fn rounding_and_format(out: &mut String) {
    out.push_str("## rupee_rounding_diff(paisa) for -250..=250\n");
    let row: Vec<String> = (-250..=250).map(|p| format!("{p}:{}", rupee_rounding_diff(p))).collect();
    for c in row.chunks(10) {
        let _ = writeln!(out, "{}", c.join(" "));
    }
    out.push_str("## div_half_up(n, d)\n");
    for (n, d) in [
        (0, 1),
        (1, 2),
        (3, 2),
        (5, 10),
        (49, 100),
        (50, 100),
        (99, 100),
        (12345, 7),
        (10_000_000_000_000, 11800),
    ] {
        let _ = writeln!(out, "{n}/{d} = {}", div_half_up(n, d, "x").unwrap());
    }
    out.push_str("## format_paisa and parsing\n");
    for p in [0, 1, 9, 10, 99, 100, 101, 12345, -1, -99, -100, -12345, 10_000_000_000_000] {
        let _ = writeln!(out, "format_paisa({p}) = {}", format_paisa(p));
    }
    for t in ["0", "1", "1.5", "12.34", "12.345", "0.005", "1234.56", "100000"] {
        let _ = writeln!(out, "parse_pkr_to_paisa({t:?}) = {:?}", parse_pkr_to_paisa(t).ok());
    }
    for t in ["0", "17", "17.5", "18.00", "100", "100.01", "abc"] {
        let _ = writeln!(out, "parse_percent_to_bp({t:?}) = {:?}", parse_percent_to_bp(t).ok());
    }
    out.push_str("## line_refund(line_total, sold, returned, refunded, n)\n");
    for lt in [1, 99, 100, 1234, 99_999] {
        for sold in [1, 2, 3, 7] {
            for n in 1..=sold.min(3) {
                let r = line_refund(lt, sold, 0, 0, n).map_err(|e| e.to_string());
                let _ = writeln!(out, "{lt} {sold} 0 0 {n} -> {r:?}");
            }
        }
    }
    let _ = writeln!(
        out,
        "second partial: {:?}",
        line_refund(1000, 3, 1, 333, 1).map_err(|e| e.to_string())
    );
    let _ = writeln!(
        out,
        "completing return: {:?}",
        line_refund(1000, 3, 2, 667, 1).map_err(|e| e.to_string())
    );
}

/// A full flow in one tax mode: stock, quote, post, receipt, partial return, sales report.
fn flow(out: &mut String, inclusive: bool) {
    let s = shop();
    s.ctx
        .conn
        .execute(
            "UPDATE app_settings SET tax_inclusive = ?1 WHERE id = 1",
            params![i64::from(inclusive)],
        )
        .unwrap();
    let a = medicine(&s, "GOLD-Alpha", 0);
    let b = medicine(&s, "GOLD-Beta", 1700);
    let c = medicine(&s, "GOLD-Gamma", 1800);
    stock(&s, a, "GA1", 50, 900, 1234);
    stock(&s, b, "GB1", 50, 3000, 4567);
    stock(&s, c, "GC1", 100, 40, 99);
    let now = s.clock.now_utc();
    shift::open(&s.ctx, &s.owner, 50_000, &now).unwrap();
    let _ = writeln!(out, "## flow tax_inclusive={}", u8::from(inclusive));
    let mut numbers = Vec::new();
    for lines in [vec![line(a, 3), line(b, 2), line(c, 7)], vec![line(c, 1), line(b, 1)]] {
        let input = SaleInput {
            lines,
            ..Default::default()
        };
        let q = pos::quote(&s.ctx, &s.owner, &input, &now).unwrap();
        let _ = writeln!(out, "quote {}", serde_json::to_string(&q).unwrap());
        let post = SaleInput {
            payments: vec![PaymentInput {
                channel: "CASH".into(),
                amount_paisa: q.grand_total_paisa,
            }],
            ..input
        };
        let r = pos::post_sale(&s.ctx, &s.owner, &post, &now).unwrap();
        // The QR payload ends in a per-install keyed signature (random), so only its visible part is recorded.
        let mut shown = serde_json::to_value(&r).unwrap();
        shown["qrPayload"] = serde_json::Value::String(unsigned_qr(&r.qr_payload));
        let _ = writeln!(out, "sale {}", serde_json::to_string(&shown).unwrap());
        let rc = pos::receipt_for(&s.ctx, &s.owner, &r.invoice_number, false, &now).unwrap();
        for l in &rc.lines {
            let _ = writeln!(out, "receipt|{}|{}|{}", u8::from(l.bold), u8::from(l.center), l.text);
        }
        let _ = writeln!(out, "receipt qr {}", unsigned_qr(&rc.qr));
        numbers.push((r.invoice_number.clone(), r.qr_payload.clone()));
    }
    let item: i64 = s
        .ctx
        .conn
        .query_row("SELECT id FROM sales_items ORDER BY id LIMIT 1", [], |r| r.get(0))
        .unwrap();
    for n in [1, 1] {
        let res = custret::post(
            &s.ctx,
            &s.owner,
            &CustomerReturnInput {
                invoice_ref: numbers[0].1.clone(),
                lines: vec![ReturnLine {
                    sales_item_id: item,
                    returned_ea: n,
                }],
                refund_mode: "CASH".into(),
                owner_pin: OWNER_PIN.into(),
            },
            &now,
        );
        match res {
            Ok(r) => {
                let _ = writeln!(out, "return {}", serde_json::to_string(&r).unwrap());
            }
            Err(e) => {
                let _ = writeln!(out, "return refused: {e}");
            }
        }
    }
    let rep = reports::sales_report(&s.ctx, &s.owner, "2026-12-07", "2026-12-07", &now).unwrap();
    let _ = writeln!(out, "sales_report {}", serde_json::to_string(&rep).unwrap());
}

fn golden_text() -> String {
    let mut out = String::new();
    out.push_str("# TREZQORA PKR golden baseline (R2-B patch B0). Generated by tests/r2b0_pkr_baseline.rs; do not edit by hand.\n");
    out.push_str(
        "# Regenerate only on purpose: R2B_WRITE_GOLDEN=1 cargo test -p trezqora-core --test r2b0_pkr_baseline r2b0_pkr_golden_file\n",
    );
    pricing_grid(&mut out);
    rounding_and_format(&mut out);
    flow(&mut out, true);
    flow(&mut out, false);
    out
}

/// "TZQ1|INV|time|total|signature" -> the same without the random signature.
fn unsigned_qr(q: &str) -> String {
    match q.rsplit_once('|') {
        Some((head, _sig)) => format!("{head}|<sig>"),
        None => q.to_string(),
    }
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/pkr_golden.txt")
}

#[test]
fn r2b0_golden_text_is_deterministic() {
    // Two independent shops (new random keys, new temp folders) must give identical text, or the golden file would flap.
    let (a, b) = (golden_text(), golden_text());
    assert_eq!(a, b, "the golden text must not depend on random keys, temp paths or the wall clock");
    assert!(!a.contains('\r'));
    assert!(a.lines().count() > 800, "the golden text looks too short");
}

#[test]
fn r2b0_pkr_golden_file() {
    let now = golden_text();
    let path = golden_path();
    if std::env::var("R2B_WRITE_GOLDEN").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &now).unwrap();
        eprintln!("wrote {} ({} bytes); commit it", path.display(), now.len());
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "testdata/pkr_golden.txt is missing. Generate it ONCE on main:\n  cd src-tauri && R2B_WRITE_GOLDEN=1 cargo test -p trezqora-core --test r2b0_pkr_baseline r2b0_pkr_golden_file\nthen commit src-tauri/core/testdata/pkr_golden.txt"
        )
    });
    let on_disk = on_disk.replace("\r\n", "\n"); // a Windows checkout may turn LF into CRLF
    if on_disk != now {
        let (i, (x, y)) = on_disk
            .lines()
            .zip(now.lines())
            .enumerate()
            .find(|(_, (x, y))| x != y)
            .unwrap_or((on_disk.lines().count().min(now.lines().count()), ("<end>", "<end>")));
        panic!("PKR behaviour changed. First difference at line {}:\n  golden : {x}\n  current: {y}\nIf this is intended, regenerate with R2B_WRITE_GOLDEN=1 and say why in the patch.", i + 1);
    }
}

// ------------------------------------------------------------------ PKR property tests (always on, no RNG crate)

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> i64 {
        (self.next() % n) as i64
    }
}

#[test]
fn r2b0_property_rupee_rounding_reaches_a_whole_rupee_half_up() {
    for p in -100_000..=100_000i64 {
        let d = rupee_rounding_diff(p);
        assert!((-49..=50).contains(&d), "{p}: {d}");
        assert_eq!((p + d).rem_euclid(100), 0, "{p} must land on a whole rupee");
        if p.rem_euclid(100) == 50 {
            assert_eq!(d, 50, "{p}: a half rupee rounds up");
        }
    }
}

#[test]
fn r2b0_property_div_half_up_matches_exact_arithmetic() {
    let mut g = Lcg(7);
    for _ in 0..20_000 {
        let n = g.below(1_000_000_000_000) as i128;
        let d = 1 + g.below(1_000_000) as i128;
        let q = div_half_up(n, d, "t").unwrap() as i128;
        assert!(
            2 * n >= (2 * q - 1) * d && 2 * n < (2 * q + 1) * d || 2 * n == (2 * q - 1) * d,
            "{n}/{d} = {q}"
        );
    }
    assert!(div_half_up(-1, 1, "t").is_err() && div_half_up(1, 0, "t").is_err());
}

#[test]
fn r2b0_property_price_row_invariants_in_both_tax_modes() {
    let mut g = Lcg(99);
    for _ in 0..20_000 {
        let (mrp, qty) = (1 + g.below(200_000), 1 + g.below(50));
        let (disc, tax) = (g.below(10_001), [0, 500, 1700, 1800, 2500][g.below(5) as usize]);
        let gross = mrp * qty;
        for incl in [true, false] {
            let (gr, d, t, inc, total) = price_row(mrp, qty, disc, tax, incl).unwrap();
            assert_eq!(gr, gross);
            assert!((0..=gross).contains(&d), "discount within gross");
            let net = gross - d;
            if incl {
                assert_eq!((t, total), (0, net), "tax-inclusive: tax is inside the price");
                assert!((0..=net).contains(&inc));
                if tax == 0 {
                    assert_eq!(inc, 0);
                }
            } else {
                assert_eq!(inc, 0);
                assert_eq!(total, net + t, "tax-added: total = net + tax");
                if tax == 0 {
                    assert_eq!(t, 0);
                }
            }
            assert!(total >= 0);
        }
    }
}

#[test]
fn r2b0_property_refunds_never_exceed_the_line_and_sum_to_it() {
    let mut g = Lcg(3);
    for _ in 0..5_000 {
        let (total, sold) = (1 + g.below(1_000_000), 1 + g.below(12));
        let (mut returned, mut refunded) = (0i64, 0i64);
        while returned < sold {
            let n = 1 + g.below((sold - returned) as u64);
            let r = line_refund(total, sold, returned, refunded, n).unwrap();
            assert!(r >= 0 && refunded + r <= total);
            returned += n;
            refunded += r;
        }
        assert_eq!(refunded, total, "returning every unit refunds exactly the line total");
        assert!(line_refund(total, sold, returned, refunded, 1).is_err());
    }
}

#[test]
fn r2b0_property_format_and_parse_round_trip() {
    let mut g = Lcg(11);
    for _ in 0..20_000 {
        let p = g.below(10_000_000_000_000);
        assert_eq!(parse_pkr_to_paisa(&format_paisa(p)).unwrap(), p, "{p}");
    }
    assert_eq!(format_paisa(-5), "-0.05");
}

#[test]
fn r2b0_property_a_posted_pkr_bill_is_a_whole_rupee_and_receipt_total_says_pkr() {
    let s = shop();
    let m = medicine(&s, "PROP-Med", 1700);
    stock(&s, m, "P1", 100, 100, 333);
    let now = s.clock.now_utc();
    shift::open(&s.ctx, &s.owner, 0, &now).unwrap();
    for qty in 1..=9 {
        let input = SaleInput {
            lines: vec![line(m, qty)],
            ..Default::default()
        };
        let q = pos::quote(&s.ctx, &s.owner, &input, &now).unwrap();
        assert_eq!(q.grand_total_paisa % 100, 0, "qty {qty}");
        assert_eq!(
            q.subtotal_paisa - q.discount_total_paisa + q.tax_total_paisa + q.rounding_diff_paisa,
            q.grand_total_paisa
        );
        let r = pos::post_sale(
            &s.ctx,
            &s.owner,
            &SaleInput {
                payments: vec![PaymentInput {
                    channel: "CASH".into(),
                    amount_paisa: q.grand_total_paisa,
                }],
                ..input
            },
            &now,
        )
        .unwrap();
        let rc = pos::receipt_for(&s.ctx, &s.owner, &r.invoice_number, false, &now).unwrap();
        assert!(
            rc.lines.iter().any(|l| l.text.starts_with("TOTAL PKR")),
            "today every receipt says TOTAL PKR"
        );
    }
}

// ------------------------------------------------------------------ TARGET tests (red today, ignored until their gate opens)

fn ent(currency: &str, tax_mode: &str) -> serde_json::Value {
    serde_json::json!({"ev": 1, "mode": "PK", "currency": currency, "tax_mode": tax_mode, "timezone": "Asia/Dubai",
        "max_branches": 1, "modules": ["POS", "INVENTORY", "PURCHASING", "FINANCE", "MULTI_COUNTER"]})
}

fn target_currency_receipt(currency: &str) {
    let s = shop_with(Some(ent(currency, "INCLUSIVE"))).unwrap_or_else(|e| panic!("a {currency} licence must be accepted: {e}"));
    let m = medicine(&s, "TGT-Med", 0);
    stock(&s, m, "T1", 10, 100, 1000);
    let now = s.clock.now_utc();
    shift::open(&s.ctx, &s.owner, 0, &now).unwrap();
    let input = SaleInput {
        lines: vec![line(m, 1)],
        ..Default::default()
    };
    let q = pos::quote(&s.ctx, &s.owner, &input, &now).unwrap();
    let r = pos::post_sale(
        &s.ctx,
        &s.owner,
        &SaleInput {
            payments: vec![PaymentInput {
                channel: "CASH".into(),
                amount_paisa: q.grand_total_paisa,
            }],
            ..input
        },
        &now,
    )
    .unwrap();
    let rc = pos::receipt_for(&s.ctx, &s.owner, &r.invoice_number, false, &now).unwrap();
    assert!(
        rc.lines.iter().any(|l| l.text.starts_with(&format!("TOTAL {currency}"))),
        "receipt must say TOTAL {currency}"
    );
    assert!(
        !rc.lines.iter().any(|l| l.text.contains("PKR")),
        "no PKR text on a {currency} receipt"
    );
}

#[test]
#[ignore = "R2-B4 gate (opening AED/SAR licences) is ON HOLD until the Owner approves; red today by design"]
fn target_aed_licence_is_accepted_and_the_receipt_says_total_aed() {
    target_currency_receipt("AED");
}

#[test]
#[ignore = "R2-B4 gate (opening AED/SAR licences) is ON HOLD until the Owner approves; red today by design"]
fn target_sar_licence_is_accepted_and_the_receipt_says_total_sar() {
    target_currency_receipt("SAR");
}

#[test]
#[ignore = "R2-C4 gate (opening EXCLUSIVE tax mode) is ON HOLD until the Owner approves; red today by design"]
fn target_exclusive_licence_is_accepted_and_the_install_prices_tax_added() {
    let s = shop_with(Some(ent("PKR", "EXCLUSIVE"))).unwrap_or_else(|e| panic!("an EXCLUSIVE licence must be accepted: {e}"));
    let inclusive: i64 = s
        .ctx
        .conn
        .query_row("SELECT tax_inclusive FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(inclusive, 0, "an EXCLUSIVE licence means prices exclude tax");
}

/// C2 start-up consistency check: the Owner asked for it explicitly (D10). Built as F5 (PRINCIPLES_GAP_REPORT section c).
const MISMATCH_EVENT: &str = "PRICING_REFUSED_TAX_MODE_MISMATCH";

#[test]
fn target_tax_mode_mismatch_refuses_to_price_and_writes_an_audit_event() {
    let s = shop();
    let m = medicine(&s, "MIS-Med", 1700);
    stock(&s, m, "M1", 10, 100, 1000);
    // The licence says INCLUSIVE; someone (or a bug) flips the stored setting to tax-added.
    s.ctx
        .conn
        .execute("UPDATE app_settings SET tax_inclusive = 0 WHERE id = 1", [])
        .unwrap();
    let (pk, clock, probe, paths) = (s.pk, s.clock.clone(), probe(), s.paths);
    drop(s.ctx);
    let ctx = app::open_app(&paths, &probe, &pk, &clock).expect("the app still opens (read-only use must work)");
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, T0).unwrap();
    let input = SaleInput {
        lines: vec![line(m, 1)],
        ..Default::default()
    };
    let e = pos::quote(&ctx, &owner, &input, T0).expect_err("pricing must be refused when the stored tax mode disagrees with the licence");
    assert!(e.to_string().to_lowercase().contains("tax mode"), "{e}");
    let n: i64 = ctx
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event_type = ?1",
            params![MISMATCH_EVENT],
            |r| r.get(0),
        )
        .unwrap();
    assert!(n >= 1, "an audit event {MISMATCH_EVENT} must be written");
    let still: i64 = ctx
        .conn
        .query_row("SELECT tax_inclusive FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(still, 0, "the check must never silently change the setting");
}
