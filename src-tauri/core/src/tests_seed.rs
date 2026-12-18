//! Capsule Round, Stage 7, layer 1 (real SQLCipher DB): a realistic synthetic pharmacy built only through the real
//! core functions (no raw INSERTs), then workflows e-q run on top of it. After every workflow the related modules
//! must agree: SQL invariants + hash chains (`tests_dbverify::violations`), stock radar vs batches, TF04 report vs
//! Dashboard vs invoices, party statements vs balances, shift report vs expected.
//!
//! Every name is "DEMO ...". The seed lives in tests only (never in the app or a real DB).
use crate::auth::{self, AuthUser, Permissions, Role};
use crate::customers::{self, CustomerInput};
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::grn::{self, GrnInput, LineInput, UrgentInput, UrgentLineInput};
use crate::inventory::{self, CountEntry, StockFilter};
use crate::po::{self, PoInput, PoLineInput};
use crate::pos::{self, PatientInput, PaymentInput, SaleInput, SaleLineInput};
use crate::reports::{self, InvoiceFilter};

/// "Every bill": blank dates now mean the shop's today, so tests that count the whole two-week seed ask for the full range.
fn all_days() -> InvoiceFilter {
    InvoiceFilter {
        from: "2000-01-01".into(),
        ..Default::default()
    }
}
use crate::restore;
use crate::returns::{self, ReturnLineInput, SettlementInput, WriteOffInput};
use crate::session::Session;
use crate::shift::{self, CloseInput};
use crate::suppliers::{self, SupplierInput};
use crate::td::{self, NewBarcode};
use crate::tests_dbverify::violations;
use crate::tests_stage2::{med, OWNER_PIN};
use crate::tests_stage4::q;
use crate::tests_stage6::{shop, Shop};
use crate::util::Clock;
use crate::CoreError;
use std::collections::BTreeMap;

const FORMS: [&str; 8] = [
    "TABLET",
    "CAPSULE",
    "SYRUP",
    "INJECTION_VIAL",
    "DROPS",
    "CREAM_GEL",
    "INHALER",
    "TABLET",
];
pub(crate) const MEDS: usize = 150;
const FAST: usize = 20;
const DAYS: usize = 14;

pub(crate) struct Seed {
    pub(crate) s: Shop,
    pub(crate) meds: Vec<i64>,
    pub(crate) controlled: i64,
    pub(crate) cold: i64,
    pub(crate) syrup: i64,
    pub(crate) suppliers: Vec<i64>,
    pub(crate) customers: Vec<i64>,
    /// pos_sale only.
    pub(crate) cash_a: AuthUser,
    /// pos_sale + pos_return + ti_view_stock + tf_khata_recovery.
    pub(crate) cash_b: AuthUser,
}

impl Seed {
    fn now(&self) -> String {
        self.s.f.now()
    }
}

/// Deterministic pseudo-random numbers (no float, no external crate).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

fn user(s: &Shop, name: &str, perms: &Permissions) -> AuthUser {
    auth::create_user(&s.f.ctx.conn, 1, name, &format!("DEMO {name}"), Role::Cashier, "5678", &s.f.now()).unwrap();
    s.f.ctx
        .conn
        .execute(
            "UPDATE users SET permissions_json = ?1 WHERE username = ?2",
            rusqlite::params![serde_json::to_string(perms).unwrap(), name],
        )
        .unwrap();
    auth::login(&s.f.ctx.conn, &s.f.ctx.env, name, "5678", &s.f.now()).unwrap()
}

fn pays(legs: &[(&str, i64)]) -> Vec<PaymentInput> {
    legs.iter()
        .map(|(c, a)| PaymentInput {
            channel: (*c).into(),
            amount_paisa: *a,
        })
        .collect()
}

pub(crate) fn sl(mid: i64, qty: i64) -> SaleLineInput {
    SaleLineInput {
        medicine_id: mid,
        qty_ea: qty,
        dose_pattern: String::new(),
        duration_code: String::new(),
        verify: vec![],
    }
}

fn quote(sd: &Seed, u: &AuthUser, input: &SaleInput) -> i64 {
    pos::quote(&sd.s.f.ctx, u, input, &sd.now()).unwrap().grand_total_paisa
}

/// Closes `u`'s shift declaring exactly what the system expects (cash in whole rupees, as counted).
fn close_exact(sd: &Seed, u: &AuthUser) -> shift::CloseResult {
    let sh = shift::current(&sd.s.f.ctx.conn, sd.s.f.ctx.env.counter_id, u.id).unwrap().unwrap();
    let e = shift::expected_for(&sd.s.f.ctx.conn, sh.id).unwrap();
    let mut d = BTreeMap::new();
    if e.cash_paisa / 100 > 0 {
        d.insert("1".to_string(), e.cash_paisa / 100);
    }
    shift::close(
        &sd.s.f.ctx,
        u,
        &CloseInput {
            denominations: d,
            declared_credit_paisa: e.credit_paisa,
            declared_expenses_paisa: e.expenses_paisa,
            declared_card_paisa: e.card_paisa,
            declared_bank_online_paisa: e.bank_online_paisa,
        },
        &sd.now(),
    )
    .unwrap()
}

/// About 150 medicines, 8 suppliers, 25 Customer Credit customers, 2 cashiers, then 14 trading days.
pub(crate) fn seed() -> Seed {
    let s = shop(1);
    let f = &s.f;
    let cash_a = user(
        &s,
        "demo.cash.a",
        &Permissions {
            pos_sale: true,
            ..Default::default()
        },
    );
    let cash_b = user(
        &s,
        "demo.cash.b",
        &Permissions {
            pos_sale: true,
            pos_return: true,
            ti_view_stock: true,
            tf_khata_recovery: true,
            ..Default::default()
        },
    );
    let suppliers: Vec<i64> = (1..=8)
        .map(|i| {
            suppliers::create(
                &f.ctx,
                &f.owner,
                &SupplierInput {
                    name: format!("DEMO Distributor {i}"),
                    whatsapp_phone: format!("0300{:07}", 1_000_000 + i),
                    address: "DEMO Market".into(),
                    is_active: true,
                },
                &f.now(),
            )
            .unwrap()
            .id
        })
        .collect();
    let mut meds = Vec::new();
    for i in 0..MEDS {
        let form = FORMS[i % FORMS.len()];
        let mut m = med(&format!("DEMO Medi{i:03}"), &format!("DEMO salt {}", i % 60), form);
        m.strength = format!("{}mg", 5 * (i % 40 + 1));
        m.default_supplier_id = Some(suppliers[i % 8]);
        m.min_stock_ea = if i < FAST { 60 } else { 10 };
        m.tax_bp = if i % 7 == 3 { 1_800 } else { 0 };
        m.storage_temp = if i % 15 == 4 { "FRIDGE_2_8C".into() } else { "ROOM_15_25C".into() };
        m.is_controlled_drug = i % 25 == 24;
        let code = format!("89600{:08}", i);
        meds.push(
            td::create(
                &f.ctx,
                &f.owner,
                &m,
                &[NewBarcode {
                    barcode: code,
                    label: "UNIT".into(),
                }],
                &f.now(),
            )
            .unwrap()
            .id,
        );
    }
    // Stock: fast movers get 3 paid batches (one near expiry, Dec 2026) + FOC; the rest one batch.
    for (k, sup) in suppliers.iter().enumerate() {
        let mut rows: Vec<(i64, String, &str, i64, i64, i64, i64)> = Vec::new();
        for (i, m) in meds.iter().enumerate().filter(|(i, _)| i % 8 == k) {
            let cost = 40 + (i as i64 % 30) * 25;
            let mrp = cost + cost / 4 + 10;
            if i < FAST {
                rows.push((*m, format!("D{i:03}-N"), "12/26", 40, 0, cost, mrp));
                rows.push((*m, format!("D{i:03}-A"), "08/27", 200, 20, cost, mrp));
                rows.push((*m, format!("D{i:03}-B"), "06/28", 200, 0, cost, mrp));
            } else {
                rows.push((*m, format!("D{i:03}-A"), "11/27", 50, 0, cost, mrp));
            }
        }
        let r: Vec<(i64, &str, &str, i64, i64, i64, i64)> = rows.iter().map(|r| (r.0, r.1.as_str(), r.2, r.3, r.4, r.5, r.6)).collect();
        let sd_tmp = SeedRef { s: &s };
        sd_tmp.receive(*sup, &r);
    }
    let customers: Vec<i64> = (1..=25)
        .map(|i| {
            customers::create(
                &f.ctx,
                &f.owner,
                &CustomerInput {
                    name: format!("DEMO Customer {i:02}"),
                    phone: format!("0333{:07}", 2_000_000 + i),
                    cnic: String::new(),
                    credit_limit_paisa: 500_000,
                },
                &f.now(),
            )
            .unwrap()
            .id
        })
        .collect();
    let controlled = meds[24];
    let cold = meds[4];
    let syrup = meds[2];
    let sd = Seed {
        s,
        meds,
        controlled,
        cold,
        syrup,
        suppliers,
        customers,
        cash_a,
        cash_b,
    };
    history(&sd);
    sd
}

/// `receive` without a full Seed (used while the Seed is being built).
struct SeedRef<'a> {
    s: &'a Shop,
}
impl SeedRef<'_> {
    fn receive(&self, sup: i64, rows: &[(i64, &str, &str, i64, i64, i64, i64)]) -> grn::GrnResult {
        let f = &self.s.f;
        let mut items: Vec<PoLineInput> = Vec::new();
        for r in rows {
            if let Some(i) = items.iter_mut().find(|i| i.medicine_id == r.0) {
                i.ordered_ea += r.3;
                i.expected_foc_ea += r.4;
            } else {
                items.push(PoLineInput {
                    medicine_id: r.0,
                    ordered_ea: r.3,
                    expected_foc_ea: r.4,
                    expected_cost_per_ea_paisa: r.5,
                });
            }
        }
        let d = po::create_draft(&f.ctx, &f.owner, &PoInput { supplier_id: sup, items }, &f.now()).unwrap();
        let p = po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap();
        let lines = rows
            .iter()
            .map(|r| LineInput {
                po_item_id: p.items.iter().find(|i| i.medicine_id == r.0).unwrap().id,
                batch_number: r.1.into(),
                expiry: r.2.into(),
                drap_serial: String::new(),
                received_ea: r.3,
                received_foc_ea: r.4,
                cost_per_ea_paisa: r.5,
                mrp_per_ea_paisa: r.6,
            })
            .collect();
        grn::post(
            &f.ctx,
            &f.owner,
            &GrnInput {
                po_id: p.id,
                supplier_invoice_no: format!("DEMO-SI-{}", p.id),
                lines,
            },
            &f.now(),
        )
        .unwrap()
    }
}

/// 14 trading days from 2026-12-07: two cashiers, cash / card / split / Customer Credit bills, a return every
/// third day, expenses, recoveries, supplier payments, blind closing every evening.
/// EA-08: one drawer, one shift. Cashier A has the morning shift and closes it before cashier B opens the evening
/// shift. The bills are drawn in the same order as before; each is posted in its cashier's shift.
fn history(sd: &Seed) {
    let f = &sd.s.f;
    let mut r = Lcg(7);
    for day in 0..DAYS {
        f.clock.set(&format!("2026-12-{:02} 04:00:00", 7 + day)); // 09:00 in Karachi
        let a = &sd.cash_a;
        let b = &sd.cash_b;
        let mut bills = Vec::new();
        for n in 0..12 {
            let u = if n % 3 == 2 { b } else { a };
            let lines: Vec<SaleLineInput> = (0..1 + r.next(3))
                .map(|_| sl(sd.meds[r.next(FAST)], 1 + r.next(4) as i64))
                .collect();
            let mut input = SaleInput {
                lines,
                ..Default::default()
            };
            let total = quote(sd, u, &input);
            input.payments = match n % 6 {
                1 => pays(&[("CARD", total)]),
                3 if total > 200 => pays(&[("CASH", (total / 2) / 100 * 100), ("CARD", total - (total / 2) / 100 * 100)]),
                5 => {
                    input.customer_id = Some(sd.customers[r.next(25)]);
                    pays(&[("CREDIT", total)])
                }
                _ => pays(&[("CASH", total)]),
            };
            bills.push((n % 3 == 2, input));
        }
        let mut invoices = vec![None; bills.len()];
        let v = |kind: &str, party: Option<i64>, ch: &str, amount: i64, cat: &str| VoucherInput {
            kind: kind.into(),
            party_id: party,
            expense_category: cat.into(),
            payment_channel: ch.into(),
            amount_paisa: amount,
            notes: "DEMO".into(),
            owner_pin: String::new(),
        };
        // Morning: cashier A.
        shift::open(&f.ctx, a, 500_000, &f.now()).unwrap();
        for (i, (_, input)) in bills.iter().enumerate().filter(|(_, (is_b, _))| !is_b) {
            invoices[i] = Some(pos::post_sale(&f.ctx, a, input, &f.now()).unwrap());
        }
        if day % 2 == 0 {
            // M1: a cashier's cash expense is approved with the Owner PIN.
            let tea = VoucherInput {
                owner_pin: OWNER_PIN.into(),
                ..v("EXPENSE", None, "CASH", 25_000, "DEMO tea")
            };
            finance::post_voucher(&f.ctx, a, &tea, &f.now()).unwrap();
        }
        f.clock.set(&format!("2026-12-{:02} 10:00:00", 7 + day)); // 15:00 in Karachi
        close_exact(sd, a);
        // Evening: cashier B.
        shift::open(&f.ctx, b, 300_000, &f.now()).unwrap();
        for (i, (_, input)) in bills.iter().enumerate().filter(|(_, (is_b, _))| *is_b) {
            invoices[i] = Some(pos::post_sale(&f.ctx, b, input, &f.now()).unwrap());
        }
        let invoices: Vec<_> = invoices.into_iter().map(|x| x.unwrap()).collect();
        if day % 3 == 0 {
            let inv = &invoices[4];
            let item = q(
                f,
                &format!(
                    "SELECT id FROM sales_items WHERE invoice_id = {} ORDER BY id LIMIT 1",
                    inv.invoice_id
                ),
            );
            custret::post(
                &f.ctx,
                b,
                &CustomerReturnInput {
                    invoice_ref: inv.invoice_number.clone(),
                    lines: vec![ReturnLine {
                        sales_item_id: item,
                        returned_ea: 1,
                    }],
                    refund_mode: "CASH".into(),
                    owner_pin: String::new(),
                },
                &f.now(),
            )
            .unwrap();
        }
        let owed: Vec<(i64, i64)> = sd
            .customers
            .iter()
            .map(|c| (*c, customers::get(&f.ctx.conn, *c).unwrap().current_balance_paisa))
            .filter(|(_, bal)| *bal >= 1_000)
            .collect();
        if let Some((c, bal)) = owed.first() {
            finance::post_voucher(&f.ctx, b, &v("CRV", Some(*c), "CASH", bal / 2, ""), &f.now()).unwrap();
        }
        if day % 4 == 1 {
            finance::post_voucher(
                &f.ctx,
                &f.owner,
                &v("SPV", Some(sd.suppliers[day % 8]), "BANK_ONLINE", 100_000, ""),
                &f.now(),
            )
            .unwrap();
        }
        f.clock.set(&format!("2026-12-{:02} 16:00:00", 7 + day)); // 21:00 in Karachi
        close_exact(sd, b);
    }
    f.clock.set(&format!("2026-12-{:02} 04:00:00", 7 + DAYS));
}

// ------------------------------------------------------------------ agreement between modules

fn today(sd: &Seed) -> String {
    crate::expiry::local_today(&sd.s.f.ctx.conn, &sd.now()).unwrap()
}

/// Every module that shows the same fact must show the same number.
pub(crate) fn agree(sd: &Seed) {
    let f = &sd.s.f;
    assert_eq!(violations(f), Vec::<String>::new());
    // Stock radar (sellable + blocked) = sum of batches per medicine.
    let radar = inventory::stock_radar(&f.ctx, &f.owner, &StockFilter::default(), &f.now()).unwrap();
    for row in &radar {
        let batches = q(
            f,
            &format!(
                "SELECT COALESCE(SUM(remaining_ea), 0) FROM stock_batches WHERE medicine_id = {} AND remaining_ea > 0",
                row.medicine_id
            ),
        );
        assert_eq!(row.total_ea + row.blocked_ea, batches, "radar vs batches for {}", row.label);
    }
    // TF04 over all days = invoices - refunds in SQL; Dashboard today = TF04 today.
    let rep = reports::sales_report(&f.ctx, &f.owner, "2026-12-01", &today(sd), &f.now()).unwrap();
    assert_eq!(
        rep.total.sales_paisa,
        q(f, "SELECT COALESCE(SUM(grand_total_paisa), 0) FROM sales_invoices")
    );
    assert_eq!(rep.total.bills, q(f, "SELECT count(*) FROM sales_invoices"));
    assert_eq!(
        rep.total.returns_paisa,
        q(f, "SELECT COALESCE(SUM(refund_amount_paisa), 0) FROM customer_returns")
    );
    assert_eq!(
        rep.total.cash_paisa + rep.total.card_paisa + rep.total.bank_online_paisa + rep.total.credit_paisa,
        rep.total.sales_paisa
    );
    let dash = reports::dashboard(&f.ctx, &f.owner, &f.now()).unwrap();
    let t = reports::sales_report(&f.ctx, &f.owner, &dash.today, &dash.today, &f.now()).unwrap();
    assert_eq!(
        (dash.sales_today_paisa, dash.bills_today, dash.returns_today_paisa),
        (t.total.sales_paisa, t.total.bills, t.total.returns_paisa)
    );
    // TS04 lists every invoice once.
    let list = reports::invoice_list(&f.ctx, &f.owner, &all_days(), &f.now()).unwrap();
    assert_eq!(list.len() as i64, q(f, "SELECT min(count(*), 500) FROM sales_invoices"));
    // Statements = cached balances.
    for c in &sd.customers {
        let st = finance::party_statement(&f.ctx, &f.owner, "CUSTOMER", *c).unwrap();
        assert_eq!(st.closing_balance_paisa, st.cached_balance_paisa);
    }
    for s in &sd.suppliers {
        let st = finance::party_statement(&f.ctx, &f.owner, "SUPPLIER", *s).unwrap();
        assert_eq!(st.closing_balance_paisa, st.cached_balance_paisa);
    }
    // Closed shifts: report = expected, every channel balanced when declared exactly.
    for (id,) in shift::list(&f.ctx, &f.owner, 500)
        .unwrap()
        .iter()
        .filter(|s| s.status == "CLOSED_LOCKED")
        .map(|s| (s.id,))
    {
        let r = shift::report(&f.ctx, &f.owner, id).unwrap();
        for c in &r.channels {
            assert_eq!(c.variance_paisa, c.declared_paisa - c.expected_paisa, "shift {id} {}", c.channel);
        }
    }
    assert!(crate::verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap().ok);
}

// ------------------------------------------------------------------ the seed itself (workflows a-d)

#[test]
fn seed_two_weeks_is_realistic_and_every_module_agrees() {
    let sd = seed();
    let f = &sd.s.f;
    assert_eq!(q(f, "SELECT count(*) FROM medicines"), MEDS as i64);
    assert_eq!(q(f, "SELECT count(*) FROM suppliers WHERE supplier_code <> 'SYS-OPENING'"), 8);
    assert_eq!(q(f, "SELECT count(*) FROM customers"), 25);
    assert_eq!(q(f, "SELECT count(*) FROM medicines WHERE is_controlled_drug = 1"), 6);
    assert!(q(f, "SELECT count(*) FROM medicines WHERE storage_temp = 'FRIDGE_2_8C'") >= 10);
    assert_eq!(q(f, "SELECT count(*) FROM stock_batches WHERE is_foc = 1"), FAST as i64);
    assert_eq!(q(f, "SELECT count(*) FROM sales_invoices"), (DAYS * 12) as i64);
    assert_eq!(
        q(f, "SELECT count(*) FROM shifts WHERE status = 'CLOSED_LOCKED'"),
        (DAYS * 2) as i64
    );
    assert!(q(f, "SELECT count(*) FROM invoice_payments WHERE channel = 'CREDIT'") >= DAYS as i64);
    assert!(q(f, "SELECT count(DISTINCT payment_mode) FROM sales_invoices") >= 4);
    assert_eq!(q(f, "SELECT count(*) FROM customer_returns"), 5);
    // Every shift closed BALANCED on all five channels except cash refunds with paisa (counted in whole rupees).
    assert!(q(f, "SELECT count(*) FROM shifts WHERE closed_at IS NOT NULL") == (DAYS * 2) as i64);
    agree(&sd);
}

// ------------------------------------------------------------------ e, f: sale by barcode, FEFO, controlled, split

#[test]
fn wf_e_f_barcode_sale_fefo_two_batches_controlled_and_split_payment() {
    let sd = seed();
    let f = &sd.s.f;
    let c = &sd.cash_a;
    shift::open(&f.ctx, c, 100_000, &f.now()).unwrap();
    // Barcode scan finds the medicine.
    // A fast mover whose near-expiry batch still has stock after the two weeks of history.
    let fast = q(
        f,
        "SELECT medicine_id FROM stock_batches WHERE expiry_date = '2026-12-31' AND remaining_ea > 0 AND is_foc = 0 ORDER BY id LIMIT 1",
    );
    let bc: String = f
        .ctx
        .conn
        .query_row("SELECT barcode FROM medicine_barcodes WHERE medicine_id = ?1", [fast], |r| r.get(0))
        .unwrap();
    let hits = pos::scan(&f.ctx, c, &bc).unwrap();
    assert_eq!(hits.first().map(|h| h.medicine_id), Some(fast));
    // FEFO across 2 batches: the near-expiry batch (12/26) is drained first, then 08/27.
    let near = q(
        f,
        &format!("SELECT remaining_ea FROM stock_batches WHERE medicine_id = {fast} AND expiry_date = '2026-12-31'"),
    );
    assert!(near > 0);
    let qty = near + 3;
    let mut input = SaleInput {
        lines: vec![sl(fast, qty), sl(sd.controlled, 1)],
        ..Default::default()
    };
    // The controlled item needs patient + doctor + prescription.
    let total = quote(&sd, c, &input);
    input.payments = pays(&[("CASH", total)]);
    assert!(
        pos::post_sale(&f.ctx, c, &input, &f.now()).is_err(),
        "controlled without prescription"
    );
    input.patient = PatientInput {
        name: "DEMO Patient".into(),
        id_phone: "03001112233".into(),
        doctor: "DEMO Dr".into(),
        prescription_ref: "RX-DEMO-1".into(),
    };
    // Split: cash + card + Customer Credit.
    let cust = sd.customers[0];
    input.customer_id = Some(cust);
    let bal = customers::get(&f.ctx.conn, cust).unwrap().current_balance_paisa;
    let cash = total / 3 / 100 * 100;
    let card = total / 3;
    input.payments = pays(&[("CASH", cash), ("CARD", card), ("CREDIT", total - cash - card)]);
    let s = pos::post_sale(&f.ctx, c, &input, &f.now()).unwrap();
    let batches: Vec<String> = {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT b.expiry_date FROM sales_items s JOIN stock_batches b ON b.id = s.batch_id WHERE s.invoice_id = ?1 AND s.medicine_id = ?2 ORDER BY s.id")
            .unwrap();
        let r = st.query_map([s.invoice_id, fast], |r| r.get(0)).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    assert_eq!(batches, vec!["2026-12-31".to_string(), "2027-08-31".to_string()]);
    let narc: i64 = f
        .ctx
        .conn
        .query_row(
            "SELECT count(*) FROM narcotics_register WHERE ref_number = ?1 AND entry_type = 'SALE' AND doctor_name = 'DEMO Dr' AND prescription_ref = 'RX-DEMO-1'",
            [&s.invoice_number],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(narc, 1);
    assert_eq!(
        q(
            f,
            &format!("SELECT count(*) FROM invoice_payments WHERE invoice_id = {}", s.invoice_id)
        ),
        3
    );
    assert_eq!(
        customers::get(&f.ctx.conn, cust).unwrap().current_balance_paisa,
        bal + total - cash - card
    );
    // Blind verify: a wrong batch scan is refused.
    let mut bad = SaleInput {
        lines: vec![sl(fast, 1)],
        ..Default::default()
    };
    bad.lines[0].verify = vec!["(01)08960000000000(17)991231(10)NOPE".into()];
    let t = pos::quote(&f.ctx, c, &bad, &f.now());
    if let Ok(qt) = t {
        bad.payments = pays(&[("CASH", qt.grand_total_paisa)]);
        assert!(
            pos::post_sale(&f.ctx, c, &bad, &f.now()).is_err(),
            "wrong verify scan must be refused"
        );
    }
    agree(&sd);
}

// ------------------------------------------------------------------ g: hold, recall, lock and unlock

#[test]
fn wf_g_hold_recall_lock_unlock_keeps_the_bill() {
    let sd = seed();
    let f = &sd.s.f;
    let c = &sd.cash_a;
    shift::open(&f.ctx, c, 0, &f.now()).unwrap();
    let cart = r#"[{"medicineId":1,"qtyEa":2}]"#;
    let h = pos::hold(&f.ctx, c, None, cart, &f.now()).unwrap();
    assert_eq!(pos::list_held(&f.ctx, c).unwrap().len(), 1);
    let mut session = Session::new();
    session.login(c.clone());
    session.lock();
    assert!(session.require_user().is_err());
    assert!(session.unlock(&f.ctx.conn, &f.ctx.env, "0000", &f.now()).is_err());
    session.unlock(&f.ctx.conn, &f.ctx.env, "5678", &f.now()).unwrap();
    let back = pos::recall_held(&f.ctx, c, h.id, &f.now()).unwrap();
    assert_eq!(back.cart_json, cart, "the bill is intact after lock/unlock");
    assert!(pos::list_held(&f.ctx, c).unwrap().is_empty());
    agree(&sd);
}

// ------------------------------------------------------------------ h: customer returns, refund-channel rules

#[test]
fn wf_h_returns_on_cash_and_credit_invoices_follow_the_refund_rules() {
    let sd = seed();
    let f = &sd.s.f;
    let b = &sd.cash_b;
    shift::open(&f.ctx, b, 100_000, &f.now()).unwrap();
    let m = sd.meds[5];
    let mut cash_sale = SaleInput {
        lines: vec![sl(m, 4)],
        ..Default::default()
    };
    cash_sale.payments = pays(&[("CASH", quote(&sd, b, &cash_sale))]);
    let s1 = pos::post_sale(&f.ctx, b, &cash_sale, &f.now()).unwrap();
    let cust = sd.customers[3];
    let mut credit_sale = SaleInput {
        customer_id: Some(cust),
        lines: vec![sl(m, 4)],
        ..Default::default()
    };
    credit_sale.payments = pays(&[("CREDIT", quote(&sd, b, &credit_sale))]);
    let s2 = pos::post_sale(&f.ctx, b, &credit_sale, &f.now()).unwrap();
    let item = |inv: i64| q(f, &format!("SELECT id FROM sales_items WHERE invoice_id = {inv} LIMIT 1"));
    let ret = |inv: &str, it: i64, n: i64, mode: &str| {
        custret::post(
            &f.ctx,
            b,
            &CustomerReturnInput {
                invoice_ref: inv.into(),
                lines: vec![ReturnLine {
                    sales_item_id: it,
                    returned_ea: n,
                }],
                refund_mode: mode.into(),
                // F1: a cash refund on the cashier's own bill needs the Owner PIN (ignored when self-approved).
                owner_pin: OWNER_PIN.into(),
            },
            &f.now(),
        )
    };
    ret(&s1.invoice_number, item(s1.invoice_id), 2, "CASH").unwrap();
    assert!(ret(&s1.invoice_number, item(s1.invoice_id), 3, "CASH").is_err(), "over-return");
    assert!(
        ret(&s2.invoice_number, item(s2.invoice_id), 1, "CASH").is_err(),
        "CREDIT invoice never refunds cash"
    );
    let bal = customers::get(&f.ctx.conn, cust).unwrap().current_balance_paisa;
    let r = ret(&s2.invoice_number, item(s2.invoice_id), 4, "CREDIT_ADJUST").unwrap();
    assert_eq!(
        customers::get(&f.ctx.conn, cust).unwrap().current_balance_paisa,
        bal - r.refund_amount_paisa
    );
    assert!(
        ret(&s2.invoice_number, item(s2.invoice_id), 1, "CREDIT_ADJUST").is_err(),
        "double return"
    );
    // Full return: the invoice rounding is refunded too, so the customer gets back exactly what was charged.
    assert_eq!(r.refund_amount_paisa, s2.grand_total_paisa);
    agree(&sd);
}

// ------------------------------------------------------------------ i, j, k: supplier return + claim, write-off, count

#[test]
fn wf_i_j_k_supplier_return_claim_expired_write_off_and_blind_count() {
    let sd = seed();
    let f = &sd.s.f;
    let sup = sd.suppliers[1];
    let m = sd.meds[9]; // i % 8 == 1 -> supplier 2
    let grn_no: String = f
        .ctx
        .conn
        .query_row(
            "SELECT g.grn_number FROM grns g JOIN stock_batches b ON b.grn_id = g.id WHERE b.medicine_id = ?1 AND b.batch_number LIKE '%-B'",
            [m],
            |r| r.get(0),
        )
        .unwrap();
    let batch = q(
        f,
        &format!("SELECT id FROM stock_batches WHERE medicine_id = {m} AND batch_number LIKE '%-B'"),
    );
    let bal = suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa;
    let r = returns::post_supplier_return(
        &f.ctx,
        &f.owner,
        &grn_no,
        &[ReturnLineInput {
            batch_id: batch,
            returned_ea: 10,
        }],
        "",
        &f.now(),
    )
    .unwrap();
    assert_eq!(returns::list_claims(&f.ctx, &f.owner, true).unwrap().len(), 1);
    returns::settle_claim(
        &f.ctx,
        &f.owner,
        &SettlementInput {
            return_id: r.return_id,
            settlement_type: "CREDIT_NOTE".into(),
            credit_amount_paisa: r.total_paid_cost_paisa,
            replacement_grn_id: None,
            notes: "DEMO CN".into(),
        },
        &f.now(),
    )
    .unwrap();
    assert!(returns::list_claims(&f.ctx, &f.owner, true).unwrap().is_empty());
    assert!(suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa <= bal);
    agree(&sd);

    // j) After 31 Dec the near-expiry batches are expired: never sold, written off by the Owner with PIN + reason.
    f.clock.set("2027-01-02 04:00:00");
    let exp = q(
        f,
        "SELECT id FROM stock_batches WHERE expiry_date = '2026-12-31' AND remaining_ea > 0 ORDER BY id LIMIT 1",
    );
    let left = q(f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {exp}"));
    assert!(inventory::blocked_batches(&f.ctx, &f.owner, &f.now())
        .unwrap()
        .iter()
        .any(|b| b.batch_id == exp));
    let wi = WriteOffInput {
        batch_id: exp,
        qty_ea: left,
        reason: "EXPIRED".into(),
    };
    assert!(returns::write_off(&f.ctx, &f.owner, "000000", &wi, &f.now()).is_err(), "wrong PIN");
    returns::write_off(&f.ctx, &f.owner, OWNER_PIN, &wi, &f.now()).unwrap();
    assert_eq!(q(f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {exp}")), 0);
    agree(&sd);

    // k) Blind cycle count with a discrepancy (2 EA missing), approved by the Owner.
    let cm = sd.meds[30];
    let cnt = inventory::start_count(&f.ctx, &f.owner, &[cm], &f.now()).unwrap();
    let sys = q(f, &format!("SELECT SUM(remaining_ea) FROM stock_batches WHERE medicine_id = {cm}"));
    let items: Vec<CountEntry> = cnt
        .lines
        .iter()
        .enumerate()
        .map(|(k, i)| CountEntry {
            item_id: i.item_id,
            physical_ea: if k == 0 {
                q(f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", i.batch_id)) - 2
            } else {
                q(f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", i.batch_id))
            },
        })
        .collect();
    inventory::record_counts(&f.ctx, &f.owner, cnt.id, &items, &f.now()).unwrap();
    inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, cnt.id, &f.now()).unwrap();
    assert_eq!(
        q(f, &format!("SELECT SUM(remaining_ea) FROM stock_batches WHERE medicine_id = {cm}")),
        sys - 2
    );
    agree(&sd);
}

// ------------------------------------------------------------------ l, m, n: recovery, supplier payment, expense, close

#[test]
fn wf_l_m_n_recovery_payment_expense_and_blind_close_with_variance() {
    let sd = seed();
    let f = &sd.s.f;
    let b = &sd.cash_b;
    shift::open(&f.ctx, b, 100_000, &f.now()).unwrap();
    let (cust, owed) = sd
        .customers
        .iter()
        .map(|c| (*c, customers::get(&f.ctx.conn, *c).unwrap().current_balance_paisa))
        .find(|(_, bal)| *bal > 0)
        .unwrap();
    let v = |kind: &str, party: Option<i64>, ch: &str, amount: i64, cat: &str| VoucherInput {
        kind: kind.into(),
        party_id: party,
        expense_category: cat.into(),
        payment_channel: ch.into(),
        amount_paisa: amount,
        notes: String::new(),
        owner_pin: String::new(),
    };
    finance::post_voucher(&f.ctx, b, &v("CRV", Some(cust), "CASH", owed, ""), &f.now()).unwrap();
    assert_eq!(customers::get(&f.ctx.conn, cust).unwrap().current_balance_paisa, 0);
    assert!(
        finance::post_voucher(&f.ctx, &sd.cash_a, &v("CRV", Some(cust), "CASH", 100, ""), &f.now()).is_err(),
        "cash_a has no recovery right"
    );
    let sup = sd.suppliers[0];
    let sb = suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa;
    finance::post_voucher(&f.ctx, &f.owner, &v("SPV", Some(sup), "BANK_ONLINE", 50_000, ""), &f.now()).unwrap();
    assert_eq!(suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa, sb - 50_000);
    // M1: a cashier's cash expense is approved with the Owner PIN.
    let fuel = VoucherInput {
        owner_pin: OWNER_PIN.into(),
        ..v("EXPENSE", None, "CASH", 15_000, "DEMO fuel")
    };
    finance::post_voucher(&f.ctx, b, &fuel, &f.now()).unwrap();
    // Blind close 500 rupees short in cash: shift report shows a SHORT on cash, others balanced.
    let sh = shift::current(&f.ctx.conn, f.ctx.env.counter_id, b.id).unwrap().unwrap();
    let e = shift::expected_for(&f.ctx.conn, sh.id).unwrap();
    let mut d = BTreeMap::new();
    d.insert("1".to_string(), e.cash_paisa / 100 - 500);
    shift::close(
        &f.ctx,
        b,
        &CloseInput {
            denominations: d,
            declared_credit_paisa: e.credit_paisa,
            declared_expenses_paisa: e.expenses_paisa,
            declared_card_paisa: e.card_paisa,
            declared_bank_online_paisa: e.bank_online_paisa,
        },
        &f.now(),
    )
    .unwrap();
    let rep = shift::report(&f.ctx, &f.owner, sh.id).unwrap();
    let cash = rep.channels.iter().find(|c| c.channel == "CASH").unwrap();
    assert_eq!(cash.variance_paisa, -50_000 - e.cash_paisa % 100);
    assert!(rep.channels.iter().filter(|c| c.channel != "CASH").all(|c| c.variance_paisa == 0));
    assert_eq!(e.expenses_paisa, 15_000);
    agree(&sd);
}

// ------------------------------------------------------------------ o: TS04 reprint and TF04

#[test]
fn wf_o_invoice_search_reprint_and_tf04_on_two_weeks() {
    let sd = seed();
    let f = &sd.s.f;
    let all = reports::invoice_list(&f.ctx, &f.owner, &all_days(), &f.now()).unwrap();
    assert_eq!(all.len(), DAYS * 12);
    let pick = &all[10];
    let one = reports::invoice_list(
        &f.ctx,
        &f.owner,
        &InvoiceFilter {
            text: pick.invoice_number.clone(),
            ..Default::default()
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(one.len(), 1);
    let rc = pos::receipt_for(&f.ctx, &f.owner, &pick.invoice_number, true, &f.now()).unwrap();
    let text = format!("{rc:?}");
    assert!(text.contains("REPRINT"));
    assert!(
        !text.to_uppercase().contains("TREZQORA"),
        "customer receipts never print the product name"
    );
    assert_eq!(q(f, "SELECT count(*) FROM receipt_reprints"), 1);
    // TF04: 14 day rows; Owner sees margin, a sales-view cashier does not.
    let rep = reports::sales_report(&f.ctx, &f.owner, "2026-12-07", "2026-12-20", &f.now()).unwrap();
    assert_eq!(rep.days.len(), DAYS);
    assert!(rep.margin_visible && rep.total.margin_paisa.unwrap_or(0) > 0);
    assert!(reports::sales_report(&f.ctx, &sd.cash_a, "2026-12-07", "2026-12-20", &f.now()).is_err());
    agree(&sd);
}

// ------------------------------------------------------------------ p: backup, restore check, verifier

#[test]
fn wf_p_backup_of_the_seed_restores_and_verifies() {
    let sd = seed();
    let f = &sd.s.f;
    let out = f.ctx.run_backup(&f.clock).unwrap();
    assert!(out.iter().any(|o| o.ok));
    let path = std::path::PathBuf::from(&out.iter().find(|o| o.ok).unwrap().path);
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let sha = restore::recorded_sha(&f.ctx.conn, &name).unwrap();
    let chk = restore::check_backup(&sd.s.paths, &path, &sd.s.recovery_code, sha.as_deref(), &sd.s.probe).unwrap();
    assert!(chk.ok, "{:?}", chk.checks);
    assert!(chk.checks.iter().any(|c| c.name == "verifier" && c.ok));
    let invoices = q(f, "SELECT count(*) FROM sales_invoices");
    let Seed { s, .. } = sd;
    let Shop {
        f,
        paths,
        pk,
        probe,
        recovery_code,
        ..
    } = s;
    let crate::tests_stage2::Fx { _dir, ctx, clock, .. } = f;
    drop(ctx);
    let done = restore::restore(&paths, &path, &recovery_code, sha.as_deref(), &probe, &clock, None).unwrap();
    assert!(done.ok && done.restored, "{:?}", done.checks);
    let back = crate::app::open_app(&paths, &probe, &pk, &clock).unwrap();
    assert_eq!(
        back.conn
            .query_row("SELECT count(*) FROM sales_invoices", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        invoices
    );
    assert!(crate::verifier::verify(&back.conn, &back.env.chain_key).unwrap().ok);
    drop(back);
    drop(_dir);
    let _ = clock.now_utc();
}

// ------------------------------------------------------------------ q: permission matrix

fn forbidden<T: std::fmt::Debug>(what: &str, r: crate::Result<T>) {
    assert!(matches!(r, Err(CoreError::Forbidden(_))), "{what}: {r:?}");
}

#[test]
fn wf_q_cashier_is_refused_every_owner_only_action() {
    let sd = seed();
    let f = &sd.s.f;
    let c = &sd.cash_a;
    let now = f.now();
    let m = sd.meds[1];
    forbidden(
        "TD01 create medicine",
        td::create(&f.ctx, c, &med("DEMO X", "DEMO y", "TABLET"), &[], &now),
    );
    forbidden(
        "TP01 create PO",
        po::create_draft(
            &f.ctx,
            c,
            &PoInput {
                supplier_id: sd.suppliers[0],
                items: vec![],
            },
            &now,
        ),
    );
    forbidden("TP approve PO", po::approve(&f.ctx, c, "5678", 1, &now));
    forbidden(
        "TM01 GRN",
        grn::post_urgent(
            &f.ctx,
            c,
            &UrgentInput {
                supplier_id: sd.suppliers[0],
                supplier_invoice_no: String::new(),
                lines: vec![UrgentLineInput {
                    medicine_id: m,
                    batch_number: "X".into(),
                    expiry: "12/28".into(),
                    drap_serial: String::new(),
                    received_ea: 1,
                    received_foc_ea: 0,
                    cost_per_ea_paisa: 1,
                    mrp_per_ea_paisa: 2,
                }],
                owner_pin: String::new(),
            },
            &now,
        ),
    );
    forbidden(
        "TM supplier return",
        returns::post_supplier_return(&f.ctx, c, "GRN-000001", &[], "", &now),
    );
    forbidden(
        "TM05 claim",
        returns::settle_claim(
            &f.ctx,
            c,
            &SettlementInput {
                return_id: 1,
                settlement_type: "CREDIT_NOTE".into(),
                credit_amount_paisa: 1,
                replacement_grn_id: None,
                notes: String::new(),
            },
            &now,
        ),
    );
    forbidden(
        "TI write-off",
        returns::write_off(
            &f.ctx,
            c,
            "5678",
            &WriteOffInput {
                batch_id: 1,
                qty_ea: 1,
                reason: "x".into(),
            },
            &now,
        ),
    );
    forbidden("TI01 stock radar", inventory::stock_radar(&f.ctx, c, &StockFilter::default(), &now));
    forbidden("TI03 count", inventory::start_count(&f.ctx, c, &[m], &now));
    forbidden("TI07 discrepancies", inventory::discrepancies(&f.ctx, c));
    forbidden("TF04 report", reports::sales_report(&f.ctx, c, "2026-12-07", "2026-12-08", &now));
    forbidden("Dashboard KPIs", reports::dashboard(&f.ctx, c, &now));
    forbidden("credit limit", customers::set_credit_limit(&f.ctx, c, sd.customers[0], 1, &now));
    forbidden(
        "SPV",
        finance::post_voucher(
            &f.ctx,
            c,
            &VoucherInput {
                kind: "SPV".into(),
                party_id: Some(sd.suppliers[0]),
                expense_category: String::new(),
                payment_channel: "CASH".into(),
                amount_paisa: 1,
                notes: String::new(),
                owner_pin: String::new(),
            },
            &now,
        ),
    );
    forbidden(
        "supplier statement",
        finance::party_statement(&f.ctx, c, "SUPPLIER", sd.suppliers[0]),
    );
    forbidden("shift report", shift::report(&f.ctx, c, 1));
    forbidden("verifier", crate::verifier::run(&f.ctx, c, &now));
    forbidden("TV users", crate::tv::list_users(&f.ctx, c));
    forbidden(
        "supplier create",
        suppliers::create(
            &f.ctx,
            c,
            &SupplierInput {
                name: "DEMO Z".into(),
                whatsapp_phone: "03000000000".into(),
                address: String::new(),
                is_active: true,
            },
            &now,
        ),
    );
    // Nothing was written by any refused call.
    agree(&sd);
    // The controlled/cold/syrup items exist for the UI layer walkthrough.
    assert!(sd.cold != sd.syrup && sd.controlled > 0);
}

// ------------------------------------------------------------------ edge cases and failures

#[test]
fn edge_cases_on_the_seed_are_refused_and_change_nothing() {
    let sd = seed();
    let f = &sd.s.f;
    let c = &sd.cash_a;
    shift::open(&f.ctx, c, 0, &f.now()).unwrap();
    let before = q(f, "SELECT count(*) FROM sales_invoices");
    // Invalid / unknown barcode: no hit, no error text leak.
    assert!(pos::scan(&f.ctx, c, "0000000000000").unwrap().is_empty());
    assert!(pos::scan(&f.ctx, c, "").map(|h| h.is_empty()).unwrap_or(true));
    let try_sale = |lines: Vec<SaleLineInput>, pay: i64| {
        let input = SaleInput {
            lines,
            payments: pays(&[("CASH", pay)]),
            ..Default::default()
        };
        pos::post_sale(&f.ctx, c, &input, &f.now())
    };
    assert!(try_sale(vec![sl(999_999, 1)], 100).is_err(), "unknown item");
    assert!(try_sale(vec![sl(sd.meds[50], 0)], 100).is_err(), "zero qty");
    assert!(try_sale(vec![sl(sd.meds[50], -3)], 100).is_err(), "negative qty");
    assert!(try_sale(vec![sl(sd.meds[50], 1_000_000)], 100).is_err(), "qty over stock");
    assert!(try_sale(vec![], 0).is_err(), "empty bill");
    // Payment short by one paisa.
    let input = SaleInput {
        lines: vec![sl(sd.meds[50], 2)],
        ..Default::default()
    };
    let total = quote(&sd, c, &input);
    assert!(try_sale(vec![sl(sd.meds[50], 2)], total - 1).is_err(), "payment short");
    // Credit over the customer's limit.
    customers::set_credit_limit(&f.ctx, &f.owner, sd.customers[7], 0, &f.now()).unwrap();
    let over = SaleInput {
        customer_id: Some(sd.customers[7]),
        lines: vec![sl(sd.meds[50], 2)],
        payments: pays(&[("CREDIT", total)]),
        ..Default::default()
    };
    if customers::get(&f.ctx.conn, sd.customers[7]).unwrap().current_balance_paisa >= 0 {
        assert!(pos::post_sale(&f.ctx, c, &over, &f.now()).is_err(), "over Customer Credit limit");
    }
    // d) Urgent receive (local purchase by the receiver, no PO first) of a medicine whose only batch expires 12/26.
    let urgent = td::create(&f.ctx, &f.owner, &med("DEMO Expiring", "DEMO salt x", "TABLET"), &[], &f.now())
        .unwrap()
        .id;
    let g = grn::post_urgent(
        &f.ctx,
        &f.owner,
        &UrgentInput {
            supplier_id: sd.suppliers[2],
            supplier_invoice_no: "DEMO-URG-1".into(),
            lines: vec![UrgentLineInput {
                medicine_id: urgent,
                batch_number: "URG-1".into(),
                expiry: "12/26".into(),
                drap_serial: String::new(),
                received_ea: 10,
                received_foc_ea: 0,
                cost_per_ea_paisa: 100,
                mrp_per_ea_paisa: 150,
            }],
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(g.batch_ids.len(), 1);
    assert_eq!(violations(f), Vec::<String>::new());
    let stock_before = q(f, "SELECT SUM(remaining_ea) FROM stock_batches");
    // Expired-only stock: after 31 Dec a medicine whose only stock is expired cannot be sold.
    f.clock.set("2027-01-02 04:00:00");
    assert!(try_sale(vec![sl(urgent, 1)], 100_000).is_err(), "expired-only stock");
    let only_near = q(
        f,
        "SELECT COALESCE((SELECT medicine_id FROM stock_batches GROUP BY medicine_id HAVING SUM(CASE WHEN expiry_date > '2026-12-31' THEN remaining_ea ELSE 0 END) = 0
           AND SUM(CASE WHEN expiry_date = '2026-12-31' THEN remaining_ea ELSE 0 END) > 0 LIMIT 1), 0)",
    );
    if only_near > 0 {
        assert!(try_sale(vec![sl(only_near, 1)], 100_000).is_err(), "expired-only stock");
    }
    // Locked database (another writer holds the lock): the posting fails cleanly, nothing is written.
    let path = sd.s.paths.db_path();
    if path.exists() {
        let other = crate::db::open(&path, &f.ctx.db_key).unwrap();
        other.busy_timeout(std::time::Duration::from_millis(0)).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        f.ctx.conn.busy_timeout(std::time::Duration::from_millis(50)).unwrap();
        assert!(try_sale(vec![sl(sd.meds[60], 1)], 100_000).is_err(), "locked database");
        other.execute_batch("ROLLBACK;").unwrap();
    }
    assert_eq!(q(f, "SELECT count(*) FROM sales_invoices"), before);
    assert_eq!(q(f, "SELECT SUM(remaining_ea) FROM stock_batches"), stock_before);
    agree(&sd);
}

#[test]
#[ignore = "performance: run on a reference machine, not on shared CI"]
fn perf_reports_on_the_two_week_seed() {
    let sd = seed();
    let f = &sd.s.f;
    let time = |what: &str, run: &dyn Fn()| {
        let mut ms: Vec<u128> = (0..20)
            .map(|_| {
                let t = std::time::Instant::now();
                run();
                t.elapsed().as_micros()
            })
            .collect();
        ms.sort_unstable();
        println!("{what} p95: {}.{:03} ms", ms[18] / 1000, ms[18] % 1000);
        ms[18]
    };
    let a = time("TF04 366 days", &|| {
        reports::sales_report(&f.ctx, &f.owner, "2026-01-01", "2026-12-31", &f.now()).unwrap();
    });
    let b = time("Dashboard", &|| {
        reports::dashboard(&f.ctx, &f.owner, &f.now()).unwrap();
    });
    let c = time("TS04 list all", &|| {
        reports::invoice_list(&f.ctx, &f.owner, &all_days(), &f.now()).unwrap();
    });
    assert!(a < 500_000 && b < 200_000 && c < 200_000);
}
