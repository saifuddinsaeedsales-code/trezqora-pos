//! CP-30 tests: crash-safe open bill. Real SQLCipher file per test, fixed clock, synthetic data.
use crate::app;
use crate::drafts::{self, DraftInput};
use crate::pos::SaleLineInput;
use crate::session::Session;
use crate::tests_dbverify::{snapshot, violations};
use crate::tests_stage2::{Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::tests_stage6::{shop, Shop};
use crate::util::Clock;
use crate::CoreError;

fn bill(lines: &[(i64, i64)]) -> DraftInput {
    DraftInput {
        customer_id: None,
        lines: lines
            .iter()
            .map(|(m, n)| SaleLineInput {
                medicine_id: *m,
                qty_ea: *n,
                dose_pattern: "1-0-1".into(),
                duration_code: "5D".into(),
                verify: vec![],
            })
            .collect(),
        cart_json: r#"[{"key":1,"label":"DEMO"}]"#.into(),
    }
}

fn draft_row(f: &Fx) -> Option<String> {
    f.ctx
        .conn
        .query_row("SELECT draft_json || '|' || updated_at FROM pos_drafts", [], |r| r.get(0))
        .ok()
}

#[test]
fn draft_survives_a_crash_and_resumes_unchanged_without_touching_the_books() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "DEMO Crashol", "TABLET", 0, false);
    stock(f, m, &[("C1", "12/28", 50, 0, 60, 100)]);
    let a = staff(f, "demo.a", r#"{"pos_sale":true}"#);
    open(f, &a);
    let before = snapshot(f);
    drafts::save(&f.ctx, &a, &bill(&[(m, 3)]), &f.now()).unwrap();
    // Every change overwrites the one draft.
    drafts::save(&f.ctx, &a, &bill(&[(m, 3), (m, 2)]), &f.now()).unwrap();
    // A draft changes no stock, number, ledger, credit, cash, report, FBR or audit row.
    assert_eq!(before, snapshot(f));
    assert_eq!(violations(f), Vec::<String>::new());

    // Crash: the process dies without any shutdown; the app is opened again from disk.
    let Shop { f, paths, pk, probe, .. } = s;
    let Fx { _dir, ctx, clock, .. } = f;
    drop(ctx);
    let ctx = app::open_app(&paths, &probe, &pk, &clock).unwrap();
    let a = crate::auth::login(&ctx.conn, &ctx.env, "demo.a", "5678", &clock.now_utc()).unwrap();
    let st = drafts::status(&ctx, &a).unwrap();
    assert_eq!((st.status.as_str(), st.lines), ("OK", 2));
    let r = drafts::resume(&ctx, &a, &clock.now_utc()).unwrap();
    assert_eq!(r.draft.lines.len(), 2);
    assert_eq!(r.draft.lines[1].qty_ea, 2);
    assert!(r.changes.is_empty(), "{:?}", r.changes);
    assert_eq!(r.old_total_paisa, Some(500));
    assert_eq!(r.new_total_paisa, Some(500));
    // Resuming posts nothing; the draft stays until the sale is posted, held or discarded.
    assert_eq!(drafts::status(&ctx, &a).unwrap().status, "OK");
    drop(ctx);
    drop(_dir);
}

#[test]
fn discard_and_an_empty_bill_delete_the_draft() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "DEMO Discardol", "TABLET", 0, false);
    stock(f, m, &[("D1", "12/28", 10, 0, 60, 100)]);
    let a = staff(f, "demo.a", r#"{"pos_sale":true}"#);
    drafts::save(&f.ctx, &a, &bill(&[(m, 1)]), &f.now()).unwrap();
    drafts::discard(&f.ctx, &a).unwrap();
    assert_eq!(drafts::status(&f.ctx, &a).unwrap().status, "NONE");
    assert!(drafts::resume(&f.ctx, &a, &f.now()).is_err());
    drafts::save(&f.ctx, &a, &bill(&[(m, 1)]), &f.now()).unwrap();
    drafts::save(&f.ctx, &a, &bill(&[]), &f.now()).unwrap(); // bill cleared on screen
    assert_eq!(q(f, "SELECT count(*) FROM pos_drafts"), 0);
    // No right, no draft.
    let none = staff(f, "demo.none", "{}");
    assert!(matches!(
        drafts::save(&f.ctx, &none, &bill(&[(m, 1)]), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(drafts::status(&f.ctx, &none), Err(CoreError::Forbidden(_))));
}

#[test]
fn crash_around_the_sale_commit_never_bills_twice() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "DEMO Commitol", "TABLET", 0, false);
    stock(f, m, &[("K1", "12/28", 50, 0, 60, 100)]);
    open(f, &f.owner);
    let d = bill(&[(m, 4)]);
    drafts::save(&f.ctx, &f.owner, &d, &f.now()).unwrap();
    let sale_of = || sale(vec![line(m, 4)]);

    // 1) The sale fails before commit (disk full at the last insert): no invoice, the draft is still there.
    f.ctx
        .conn
        .execute_batch("CREATE TEMP TRIGGER boom BEFORE INSERT ON invoice_payments BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
        .unwrap();
    assert!(sell(f, &f.owner, sale_of()).is_err());
    f.ctx.conn.execute_batch("DROP TRIGGER boom;").unwrap();
    assert_eq!(q(f, "SELECT count(*) FROM sales_invoices"), 0);
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "OK");

    // 2) The draft delete fails inside the sale: the whole sale rolls back (one transaction).
    f.ctx
        .conn
        .execute_batch("CREATE TEMP TRIGGER boom BEFORE DELETE ON pos_drafts BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
        .unwrap();
    assert!(sell(f, &f.owner, sale_of()).is_err());
    f.ctx.conn.execute_batch("DROP TRIGGER boom;").unwrap();
    assert_eq!(q(f, "SELECT count(*) FROM sales_invoices"), 0);
    assert_eq!(q(f, "SELECT count(*) FROM stock_movements WHERE movement_type = 'SALE_OUT'"), 0);

    // 3) Committed: the draft is gone in the same transaction; nothing can be resumed and billed again.
    sell(f, &f.owner, sale_of()).unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "NONE");
    assert!(drafts::resume(&f.ctx, &f.owner, &f.now()).is_err());
    assert_eq!(q(f, "SELECT count(*) FROM sales_invoices"), 1);

    // 4) Holding the bill (F2) also takes the draft away in its transaction.
    drafts::save(&f.ctx, &f.owner, &d, &f.now()).unwrap();
    crate::pos::hold(&f.ctx, &f.owner, None, r#"[{"medicineId":1}]"#, &f.now()).unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "NONE");
    assert_eq!(violations(f), Vec::<String>::new());
}

#[test]
fn resume_reports_changed_price_stock_and_expiry_before_payment() {
    let s = shop(1);
    let f = &s.f;
    // Price: FEFO batch P1 (Rs 1.00) expires end of Jan 2027; after that P2 (Rs 1.20) is sold.
    let price = medicine(f, "DEMO Pricol", "TABLET", 0, false);
    stock(f, price, &[("P1", "01/27", 10, 0, 60, 100)]);
    stock(f, price, &[("P2", "12/28", 10, 0, 60, 120)]);
    // Expiry: only one batch, expiring end of Jan 2027.
    let exp = medicine(f, "DEMO Expirol", "TABLET", 0, false);
    stock(f, exp, &[("E1", "01/27", 10, 0, 60, 100)]);
    // Stock: 10 EA; another cashier sells 6 while the draft waits.
    let few = medicine(f, "DEMO Fewol", "TABLET", 0, false);
    stock(f, few, &[("F1", "12/28", 10, 0, 60, 100)]);
    let a = staff(f, "demo.a", r#"{"pos_sale":true}"#);
    drafts::save(&f.ctx, &a, &bill(&[(price, 2), (exp, 1), (few, 8)]), &f.now()).unwrap();
    let r0 = drafts::resume(&f.ctx, &a, &f.now()).unwrap();
    assert!(r0.changes.is_empty(), "{:?}", r0.changes);

    let b = staff(f, "demo.b", r#"{"pos_sale":true}"#);
    open(f, &b);
    sell(f, &b, sale(vec![line(few, 6)])).unwrap();
    f.clock.set("2027-02-01 05:00:00");
    let r = drafts::resume(&f.ctx, &a, &f.now()).unwrap();
    let all = r.changes.join(" | ");
    assert!(all.contains("Line 1") && all.contains("was 2.00, now 2.40"), "{all}");
    assert!(r.changes.iter().any(|c| c.starts_with("Line 2:")), "{all}");
    assert!(
        r.changes.iter().any(|c| c.starts_with("Line 3:") && c.contains("only 4 EA")),
        "{all}"
    );
    assert_eq!(r.new_total_paisa, None, "the bill cannot be paid as it stands");
    // The draft itself is unchanged: quantities are never adjusted silently.
    assert_eq!(r.draft.lines.iter().map(|l| l.qty_ea).collect::<Vec<_>>(), vec![2, 1, 8]);
}

#[test]
fn another_user_never_sees_or_changes_the_draft() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "DEMO Privatol", "TABLET", 0, false);
    stock(f, m, &[("V1", "12/28", 10, 0, 60, 100)]);
    let a = staff(f, "demo.a", r#"{"pos_sale":true}"#);
    let b = staff(f, "demo.b", r#"{"pos_sale":true}"#);
    drafts::save(&f.ctx, &a, &bill(&[(m, 2)]), &f.now()).unwrap();
    let row = draft_row(f);
    for u in [&b, &f.owner] {
        assert_eq!(drafts::status(&f.ctx, u).unwrap().status, "NONE");
        assert!(drafts::resume(&f.ctx, u, &f.now()).is_err());
        drafts::discard(&f.ctx, u).unwrap(); // only their own (empty) draft
    }
    open(f, &b);
    sell(f, &b, sale(vec![line(m, 1)])).unwrap(); // b's sale clears only b's draft
    assert_eq!(draft_row(f), row, "A's draft is untouched");
    assert_eq!(drafts::status(&f.ctx, &a).unwrap().status, "OK");
}

#[test]
fn a_locked_session_reaches_no_draft() {
    // Commands take the user from the session (`td_ctx` -> `require_user`); a locked or logged-out session gets none,
    // so a reload or restart cannot show or resume a draft before the PIN is entered.
    let s = shop(1);
    let f = &s.f;
    let a = staff(f, "demo.a", r#"{"pos_sale":true}"#);
    let m = medicine(f, "DEMO Lockol", "TABLET", 0, false);
    stock(f, m, &[("L1", "12/28", 10, 0, 60, 100)]);
    drafts::save(&f.ctx, &a, &bill(&[(m, 1)]), &f.now()).unwrap();
    let mut session = Session::new();
    session.login(a.clone());
    session.lock();
    assert!(session.require_user().is_err());
    assert!(session.unlock(&f.ctx.conn, &f.ctx.env, "0000", &f.now()).is_err());
    session.unlock(&f.ctx.conn, &f.ctx.env, "5678", &f.now()).unwrap();
    let u = session.require_user().unwrap();
    assert_eq!(drafts::status(&f.ctx, u).unwrap().status, "OK");
    let fresh = Session::new(); // after a restart nobody is logged in
    assert!(fresh.require_user().is_err());
}

#[test]
fn a_corrupt_draft_never_blocks_startup_or_billing() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "DEMO Corruptol", "TABLET", 0, false);
    stock(f, m, &[("X1", "12/28", 10, 0, 60, 100)]);
    open(f, &f.owner);
    for bad in ["{not json", r#"{"lines":[]}"#, r#"{"lines":"x"}"#] {
        f.ctx
            .conn
            .execute(
                "INSERT OR REPLACE INTO pos_drafts(counter_id, user_id, draft_json, snapshot_json, updated_at) VALUES (?1, ?2, ?3, 'garbage', ?4)",
                rusqlite::params![f.ctx.env.counter_id, f.owner.id, bad, f.now()],
            )
            .unwrap();
        let st = drafts::status(&f.ctx, &f.owner).unwrap();
        assert_eq!(st.status, "CORRUPT", "{bad}");
        let e = drafts::resume(&f.ctx, &f.owner, &f.now()).unwrap_err().to_string();
        assert!(e.contains("cannot be read"), "{e}");
    }
    // Billing goes on and the sale clears the corrupt draft.
    sell(f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "NONE");
    // Overwrite and discard also work on a corrupt row.
    f.ctx
        .conn
        .execute(
            "INSERT INTO pos_drafts(counter_id, user_id, draft_json, updated_at) VALUES (?1, ?2, X'00FF', ?3)",
            rusqlite::params![f.ctx.env.counter_id, f.owner.id, f.now()],
        )
        .unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "CORRUPT");
    drafts::save(&f.ctx, &f.owner, &bill(&[(m, 1)]), &f.now()).unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "OK");
    drafts::discard(&f.ctx, &f.owner).unwrap();
    assert_eq!(drafts::status(&f.ctx, &f.owner).unwrap().status, "NONE");
    let _ = OWNER_PIN;
}
