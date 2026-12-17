//! SAP-grade round, item 1: a repeatable speed test on a large synthetic pharmacy.
//!
//! Default (every `cargo test`): a small copy of the same data (1,000 medicines, 2,000 batches, 1,000 invoices) so the
//! test itself never rots; it checks the counter target and that the data is sound.
//! Full size (100,000 medicines, 200,000 batches, 100,000 invoices), release build, numbers printed:
//! `TZ_PERF_FULL=1 cargo test --release -p trezqora-core --lib perf_scale -- --nocapture`
//!
//! Medicines and barcodes are written with one SQL statement (master data, not chained, the FTS index is kept by its
//! triggers). Every batch comes from a real GRN (`grn::post`) and every invoice from a real sale (`pos::post_sale`),
//! so stock movements, ledgers and hash chains are exactly what the shop would have. Every name is synthetic.
use crate::app::{self, AppPaths, CoreContext, SetupInput};
use crate::auth::{self, AuthUser};
use crate::grn::{self, GrnInput, LineInput};
use crate::inventory::{self, StockFilter};
use crate::license::LicensePayload;
use crate::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use crate::po::{self, PoInput, PoLineInput};
use crate::pos::{self, PaymentInput, SaleInput, SaleLineInput};
use crate::reports::{self, InvoiceFilter};
use crate::suppliers::{self, SupplierInput};
use crate::util::{Clock, FixedClock};
use crate::{shift, td, vendor, verifier};
use std::time::{Duration, Instant};

const PIN: &str = "123456";
/// Blueprint Section 0 / this round: a counter action must answer in under 200 ms.
const COUNTER_LIMIT: Duration = Duration::from_millis(200);
/// Back-office guard (not a counter action): TF04 over a year measured about 0.5-0.75 s at full scale on the dev
/// container; this bound catches a regression without pretending the report is a counter action.
const REPORT_LIMIT: Duration = Duration::from_millis(1000);

struct Big {
    _dir: tempfile::TempDir,
    ctx: Option<CoreContext>,
    paths: AppPaths,
    pk: ed25519_dalek::VerifyingKey,
    probe: FixedProbe,
    clock: FixedClock,
    owner: AuthUser,
    meds: i64,
}

impl Big {
    fn ctx(&self) -> &CoreContext {
        self.ctx.as_ref().expect("open")
    }
    fn now(&self) -> String {
        self.clock.now_utc()
    }
}

fn setup() -> Big {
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
        board: Some("BOARD-PERF-1".into()),
        cpu: Some("CPU-PERF-2".into()),
        disk: Some("DISK-PERF-3".into()),
    });
    let machine = MachineId::from_parts(&probe.probe());
    let key = vendor::issue_license(
        &sk,
        &LicensePayload {
            v: 1,
            license_id: "LIC-PERF".into(),
            customer: "Synthetic".into(),
            machine_id: machine.to_string(),
            plan: "SINGLE".into(),
            max_counters: 1,
            issued_at: "2026-12-01".into(),
            expiry_date: "2027-12-07".into(),
        },
    )
    .unwrap();
    let clock = FixedClock::new("2026-12-07 08:00:00");
    let input = SetupInput {
        license_key: key,
        pharmacy_name: "Synthetic Pharmacy".into(),
        pharmacy_address: String::new(),
        pharmacy_phone: String::new(),
        owner_username: "owner".into(),
        owner_full_name: "Synthetic Owner".into(),
        owner_pin: PIN.into(),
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
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", PIN, &clock.now_utc()).unwrap();
    Big {
        _dir: dir,
        ctx: Some(ctx),
        paths,
        pk,
        probe,
        clock,
        owner,
        meds: 0,
    }
}

/// Master data in one statement: `meds` medicines (ids 1..=meds) with one unit barcode each.
fn add_medicines(b: &mut Big, meds: i64) {
    b.ctx()
        .conn
        .execute_batch(&format!(
            "BEGIN;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {meds})
             INSERT INTO medicines(id, product_code, brand_name, generic_formula, strength, manufacturer, dedup_signature,
                                   strips_per_box, ea_per_strip, min_stock_ea, tax_bp)
                SELECT i, 'SYN-' || printf('%06d', i), 'Synbrand ' || i, 'synthsalt ' || (i % 997), '500mg', 'Synlab ' || (i % 50),
                       'syn-sig-' || i, 1, 10, 20, CASE WHEN i % 4 = 0 THEN 1800 ELSE 0 END FROM n;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {meds})
             INSERT INTO medicine_barcodes(medicine_id, barcode, pack_multiplier_ea, label)
                SELECT i, '899' || printf('%010d', i), 1, 'UNIT' FROM n;
             COMMIT;"
        ))
        .unwrap();
    b.meds = meds;
}

/// Two batches per medicine through real GRNs (500 medicines per purchase order).
fn add_batches(b: &Big) {
    let ctx = b.ctx();
    let sup = suppliers::create(
        ctx,
        &b.owner,
        &SupplierInput {
            name: "Synthetic Distributor".into(),
            whatsapp_phone: "03000000000".into(),
            address: String::new(),
            is_active: true,
        },
        &b.now(),
    )
    .unwrap()
    .id;
    let mut first = 1i64;
    while first <= b.meds {
        let last = (first + 499).min(b.meds);
        let items: Vec<PoLineInput> = (first..=last)
            .map(|m| PoLineInput {
                medicine_id: m,
                ordered_ea: 2_000,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: 1_000,
            })
            .collect();
        let d = po::create_draft(ctx, &b.owner, &PoInput { supplier_id: sup, items }, &b.now()).unwrap();
        let p = po::approve(ctx, &b.owner, PIN, d.id, &b.now()).unwrap();
        let lines = p
            .items
            .iter()
            .flat_map(|it| {
                [("A", "06/28"), ("B", "12/29")].map(|(tag, exp)| LineInput {
                    po_item_id: it.id,
                    batch_number: format!("{tag}{}", it.medicine_id),
                    expiry: exp.into(),
                    drap_serial: String::new(),
                    received_ea: 1_000,
                    received_foc_ea: 0,
                    cost_per_ea_paisa: 1_000,
                    mrp_per_ea_paisa: 1_500 + (it.medicine_id % 7) * 10,
                })
            })
            .collect();
        grn::post(
            ctx,
            &b.owner,
            &GrnInput {
                po_id: p.id,
                supplier_invoice_no: format!("SINV-{first}"),
                lines,
            },
            &b.now(),
        )
        .unwrap();
        first = last + 1;
    }
}

fn sale_of(meds: &[i64]) -> SaleInput {
    SaleInput {
        lines: meds
            .iter()
            .map(|m| SaleLineInput {
                medicine_id: *m,
                qty_ea: 2,
                dose_pattern: String::new(),
                duration_code: String::new(),
                verify: vec![],
            })
            .collect(),
        ..Default::default()
    }
}

fn sell(b: &Big, meds: &[i64]) -> pos::SaleResult {
    let mut input = sale_of(meds);
    let total = pos::quote(b.ctx(), &b.owner, &input, &b.now()).unwrap().grand_total_paisa;
    input.payments = vec![PaymentInput {
        channel: "CASH".into(),
        amount_paisa: total,
    }];
    pos::post_sale(b.ctx(), &b.owner, &input, &b.now()).unwrap()
}

/// `invoices` real sales, two lines each, spread over the days before "now" (one every 90 seconds).
fn add_invoices(b: &Big, invoices: i64) {
    shift::open(b.ctx(), &b.owner, 50_000, &b.now()).unwrap();
    let t = Instant::now();
    let step = (invoices / 10).max(1);
    for i in 0..invoices {
        if i > 0 && i % step == 0 {
            println!("  {i} invoices posted, {:?}", t.elapsed());
        }
        let m1 = 1 + (i * 7919) % b.meds;
        let m2 = 1 + (i * 104_729 + 13) % b.meds;
        let pair = if m1 == m2 { vec![m1] } else { vec![m1, m2] };
        sell(b, &pair);
        b.clock.advance(90);
    }
}

#[derive(Default)]
struct Sheet(Vec<(String, u128, u128, u128)>);

impl Sheet {
    /// Runs `f` `n` times; records median / p95 / max in microseconds and returns the p95.
    fn time(&mut self, what: &str, n: usize, mut f: impl FnMut()) -> Duration {
        let mut v: Vec<u128> = (0..n)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed().as_micros()
            })
            .collect();
        v.sort_unstable();
        let p95 = v[((v.len() * 95).div_ceil(100)).saturating_sub(1)];
        self.0.push((what.to_string(), v[(v.len() - 1) / 2], p95, *v.last().unwrap_or(&0)));
        Duration::from_micros(p95 as u64)
    }
    fn print(&self) {
        println!("{:<52} {:>12} {:>12} {:>12}", "action", "median ms", "p95 ms", "max ms");
        for (w, m, p, x) in &self.0 {
            let f = |us: u128| format!("{}.{:03}", us / 1000, us % 1000);
            println!("{:<52} {:>12} {:>12} {:>12}", w, f(*m), f(*p), f(*x));
        }
    }
}

/// (medicines, invoices). Batches are always two per medicine. `TZ_PERF_MEDS` / `TZ_PERF_INVOICES` override the size
/// for a diagnosis run.
fn sizes() -> (i64, i64) {
    let n = |k: &str, d: i64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    if std::env::var("TZ_PERF_FULL").ok().as_deref() == Some("1") {
        (n("TZ_PERF_MEDS", 100_000), n("TZ_PERF_INVOICES", 100_000))
    } else {
        (1_000, 1_000)
    }
}

#[test]
fn perf_scale_counter_and_back_office() {
    let (meds, invoices) = sizes();
    let t0 = Instant::now();
    let mut b = setup();
    add_medicines(&mut b, meds);
    let t_meds = t0.elapsed();
    add_batches(&b);
    let t_batches = t0.elapsed();
    add_invoices(&b, invoices);
    let t_inv = t0.elapsed();
    let count = |sql: &str| -> i64 { b.ctx().conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM medicines"), meds);
    assert_eq!(count("SELECT count(*) FROM stock_batches"), meds * 2);
    assert_eq!(count("SELECT count(*) FROM sales_invoices"), invoices);
    println!(
        "fixture: {meds} medicines {:?}, {} batches by {:?}, {invoices} invoices by {:?}",
        t_meds,
        meds * 2,
        t_batches,
        t_inv
    );

    let mut s = Sheet::default();
    let reps = 20;

    // Open: what the shell does at start-up after the hardware probe (keyring, licence, clock, migrations, index).
    b.ctx = None;
    let mut open_ctx = None;
    s.time("open (open_app: keyring, licence, clock, index)", 3, || {
        open_ctx = None;
        open_ctx = Some(app::open_app(&b.paths, &b.probe, &b.pk, &b.clock).unwrap());
    });
    b.ctx = open_ctx;
    let ctx = b.ctx();
    let owner = &b.owner;
    let now = b.now();

    let mut k = 0i64;
    let mut next = || {
        k += 1;
        1 + (k * 7_777) % meds
    };
    let search = s.time("search: TD01 text 'Synbrand 4' (20 hits)", reps, || {
        assert!(!td::search(ctx, owner, "Synbrand 4", 20, false).unwrap().is_empty());
    });
    let scan_bc = s.time("search: counter scan, barcode", reps, || {
        let m = next();
        assert!(!pos::scan(ctx, owner, &format!("899{m:010}")).unwrap().is_empty());
    });
    let scan_txt = s.time("search: counter picker, generic 'synthsalt 12'", reps, || {
        assert!(!td::search(ctx, owner, "synthsalt 12", 20, false).unwrap().is_empty());
    });
    let add_line = s.time("add line: quote of a 5-line bill", reps, || {
        let ms: Vec<i64> = (0..5).map(|_| next()).collect();
        pos::quote(ctx, owner, &sale_of(&ms), &now).unwrap();
    });
    let post = s.time("post bill: 3 lines, cash (quote + post)", reps, || {
        let ms = [next(), next() + 1, next() + 2].map(|m| 1 + (m - 1) % meds);
        sell(&b, &ms);
        b.clock.advance(30);
    });
    let now = b.now();

    // GRN with 20 lines (one PO).
    let sup: i64 = ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Synthetic Distributor'", [], |r| r.get(0))
        .unwrap();
    s.time("GRN: post 20 lines (PO approved beforehand)", 3, || {
        let items: Vec<PoLineInput> = (0..20)
            .map(|_| PoLineInput {
                medicine_id: next(),
                ordered_ea: 100,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: 1_000,
            })
            .collect::<Vec<_>>();
        let mut seen = std::collections::BTreeSet::new();
        let items: Vec<PoLineInput> = items.into_iter().filter(|i| seen.insert(i.medicine_id)).collect();
        let d = po::create_draft(ctx, owner, &PoInput { supplier_id: sup, items }, &now).unwrap();
        let p = po::approve(ctx, owner, PIN, d.id, &now).unwrap();
        let lines = p
            .items
            .iter()
            .map(|it| LineInput {
                po_item_id: it.id,
                batch_number: format!("G{}-{}", it.id, it.medicine_id),
                expiry: "12/30".into(),
                drap_serial: String::new(),
                received_ea: 100,
                received_foc_ea: 0,
                cost_per_ea_paisa: 1_000,
                mrp_per_ea_paisa: 1_600,
            })
            .collect();
        grn::post(
            ctx,
            owner,
            &GrnInput {
                po_id: p.id,
                // EA-10: required and unique per supplier.
                supplier_invoice_no: format!("PERF-SI-{}", p.id),
                lines,
            },
            &now,
        )
        .unwrap();
    });

    // Reports.
    s.time("report: TS04 invoice list, shop today", 5, || {
        reports::invoice_list(ctx, owner, &InvoiceFilter::default(), &now).unwrap();
    });
    s.time("report: TS04 invoice list, all dates, text 'INV'", 5, || {
        reports::invoice_list(
            ctx,
            owner,
            &InvoiceFilter {
                text: "INV".into(),
                from: "2000-01-01".into(),
                to: String::new(),
            },
            &now,
        )
        .unwrap();
    });
    let tf04 = s.time("report: TF04 sales, 365 days", 3, || {
        reports::sales_report(ctx, owner, "2026-12-01", "2027-11-30", &now).unwrap();
    });
    s.time("report: Dashboard", 5, || {
        reports::dashboard(ctx, owner, &now).unwrap();
    });
    s.time("report: TI01 stock radar, all", 3, || {
        inventory::stock_radar(ctx, owner, &StockFilter::default(), &now).unwrap();
    });
    s.time("report: TI01 expiry radar, 90 days", 3, || {
        inventory::expiry_radar(ctx, owner, 90, &now).unwrap();
    });
    s.time("report: TI01 dead stock, 90 days", 3, || {
        inventory::dead_stock(ctx, owner, 90, &now).unwrap();
    });

    // Backup and verifier: what the shell holds the application lock for, and the off-lock part.
    let mut job = None;
    s.time("backup: prepare (under the lock)", 1, || {
        job = Some(ctx.prepare_backup("MANUAL", &b.clock).unwrap());
    });
    let job = job.unwrap();
    let mut outcomes = Vec::new();
    s.time("backup: snapshot + encrypt + write (off the lock)", 1, || {
        outcomes = job.execute();
    });
    assert!(
        outcomes.iter().all(|o| o.ok),
        "{:?}",
        outcomes.iter().map(|o| &o.error).collect::<Vec<_>>()
    );
    s.time("backup: finish (under the lock)", 1, || {
        ctx.finish_backup(&job, &outcomes, &b.clock).unwrap();
    });
    let vjob = verifier::prepare(ctx, owner).unwrap();
    let mut report = None;
    s.time("verifier: full run (off the lock)", 1, || {
        report = Some(vjob.execute().unwrap());
    });
    let report = report.unwrap();
    s.print();
    assert!(
        report.ok,
        "the synthetic data must verify clean: {:?}",
        &report.issues[..report.issues.len().min(5)]
    );

    // Back office: the bound the two-week seed already uses for TF04 (`tests_seed::perf_reports_on_the_two_week_seed`).
    assert!(tf04 < REPORT_LIMIT, "TF04 365 days p95 {tf04:?} is over {REPORT_LIMIT:?}");
    for (what, p95) in [
        ("TD01 search", search),
        ("barcode scan", scan_bc),
        ("generic search", scan_txt),
        ("add line (quote)", add_line),
        ("post bill", post),
    ] {
        assert!(p95 < COUNTER_LIMIT, "{what} p95 {p95:?} is over {COUNTER_LIMIT:?}");
    }
}

/// TF04 sums per day must equal the per-invoice sums (one sub-query per value, the way TF04 first computed them), for
/// the Owner (cost, FOC, margin) and for a viewer without cost rights.
#[test]
fn tf04_day_totals_equal_the_per_invoice_sums() {
    let mut b = setup();
    add_medicines(&mut b, 300);
    add_batches(&b);
    add_invoices(&b, 300);
    let ctx = b.ctx();
    // A return, so the return columns and the cost given back are covered too.
    let inv: (String, i64) = ctx
        .conn
        .query_row(
            "SELECT i.invoice_number, s.id FROM sales_invoices i JOIN sales_items s ON s.invoice_id = i.id ORDER BY i.id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    crate::custret::post(
        ctx,
        &b.owner,
        &crate::custret::CustomerReturnInput {
            invoice_ref: inv.0,
            lines: vec![crate::custret::ReturnLine {
                sales_item_id: inv.1,
                returned_ea: 1,
            }],
            refund_mode: "CASH".into(),
            owner_pin: PIN.into(),
        },
        &b.now(),
    )
    .unwrap();
    let old: Vec<i64> = ctx
        .conn
        .query_row(
            "SELECT COUNT(*), SUM(subtotal_paisa), SUM(discount_total_paisa), SUM(rounding_diff_paisa), SUM(grand_total_paisa),
                    SUM(tax_total_paisa + (SELECT COALESCE(SUM(tax_included_paisa), 0) FROM sales_items WHERE invoice_id = i.id)),
                    SUM((SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CASH')),
                    SUM((SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CARD')),
                    SUM((SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'BANK_ONLINE')),
                    SUM((SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CREDIT')),
                    SUM((SELECT COALESCE(SUM(sold_ea * cost_per_ea_paisa), 0) FROM sales_items WHERE invoice_id = i.id)),
                    SUM((SELECT COALESCE(SUM(line_total_paisa), 0) FROM sales_items WHERE invoice_id = i.id AND is_foc = 1)),
                    (SELECT COALESCE(SUM(refund_amount_paisa), 0) FROM customer_returns),
                    (SELECT COALESCE(SUM(ri.returned_ea * s.cost_per_ea_paisa), 0)
                       FROM customer_return_items ri JOIN sales_items s ON s.id = ri.sales_item_id)
             FROM sales_invoices i",
            [],
            |r| (0..14).map(|k| r.get(k)).collect(),
        )
        .unwrap();
    let viewer = {
        crate::auth::create_user(&ctx.conn, 1, "viewer", "Viewer", crate::auth::Role::Cashier, "5678", &b.now()).unwrap();
        ctx.conn
            .execute(
                "UPDATE users SET permissions_json = '{\"pos_sale\":true,\"tx_view_sales\":true}' WHERE username = 'viewer'",
                [],
            )
            .unwrap();
        auth::login(&ctx.conn, &ctx.env, "viewer", "5678", &b.now()).unwrap()
    };
    for (u, owner) in [(&b.owner, true), (&viewer, false)] {
        let t = reports::sales_report(ctx, u, "2026-12-01", "2027-11-30", &b.now()).unwrap().total;
        let got = [
            t.bills,
            t.gross_paisa,
            t.discount_paisa,
            t.rounding_paisa,
            t.sales_paisa,
            t.tax_paisa,
            t.cash_paisa,
            t.card_paisa,
            t.bank_online_paisa,
            t.credit_paisa,
        ];
        assert_eq!(got.to_vec(), old[..10].to_vec());
        assert_eq!(t.returns_paisa, old[12]);
        assert_eq!(t.net_paisa, old[4] - old[12]);
        if owner {
            assert_eq!(t.cost_paisa, Some(old[10] - old[13]));
            assert_eq!(t.foc_sales_paisa, Some(old[11]));
            assert_eq!(t.margin_paisa, Some(old[4] - old[12] - (old[10] - old[13])));
        } else {
            assert_eq!((t.cost_paisa, t.foc_sales_paisa, t.margin_paisa), (None, None, None));
        }
    }
}
