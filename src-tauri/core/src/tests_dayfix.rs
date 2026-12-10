//! Day-cut regression (shop timezone), written before the fix (red first).
//! A bill posted at 00:51 Asia/Karachi is 19:51 UTC of the previous calendar day. The shop day is the Karachi day, so the
//! report defaults must be the shop's today, never the UTC date and never the PC's date. Synthetic data only.
use crate::reports::{self, InvoiceFilter};
use crate::settings;
use crate::shift::{self, CloseInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{healthy, line, medicine, open, sale, sell, staff, stock};

const EVENING: &str = "2026-12-09 18:00:00"; // 23:00 on 9 Dec in Karachi
const NIGHT: &str = "2026-12-09 19:51:00"; // 00:51 on 10 Dec in Karachi
const NOW: &str = "2026-12-09 19:55:00";

/// An Owner shift with one bill at 23:00 PKT (9 Dec) and one at 00:51 PKT (10 Dec).
fn two_bills() -> (Fx, i64) {
    let f = fx();
    let m = medicine(&f, "DAY-Testamol", "TABLET", 0, false);
    stock(&f, m, &[("DAY-1", "12/30", 100, 10, 100, 200)]);
    f.clock.set(EVENING);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    f.clock.set(NIGHT);
    sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    f.clock.set(NOW);
    (f, m)
}

#[test]
fn day_fix_an_invoice_at_0051_pkt_is_the_next_local_day_and_found_by_the_shop_today() {
    let (f, _) = two_bills();
    let day = |from: &str, to: &str| {
        reports::invoice_list(
            &f.ctx,
            &f.owner,
            &InvoiceFilter {
                text: String::new(),
                from: from.into(),
                to: to.into(),
            },
            NOW,
        )
        .unwrap()
    };
    // Explicit ranges already cut by the Karachi day (regression guard).
    let ten = day("2026-12-10", "2026-12-10");
    assert_eq!(ten.len(), 1);
    assert_eq!(ten[0].local_date, "2026-12-10", "19:51 UTC is 10 Dec in Karachi");
    assert_eq!(ten[0].items_ea, 2);
    let nine = day("2026-12-09", "2026-12-09");
    assert_eq!(nine.len(), 1);
    assert_eq!(nine[0].local_date, "2026-12-09");
    assert_eq!(nine[0].items_ea, 1);
    // Blank dates and blank search = the shop's today (10 Dec), not the UTC date (9 Dec) and not all history.
    let blank = day("", "");
    assert_eq!(blank.len(), 1, "blank range must be the shop's today only");
    assert_eq!(blank[0].local_date, "2026-12-10");
    // Searching by text with blank dates still looks at every date, so an old bill is never hidden.
    let by_text = reports::invoice_list(
        &f.ctx,
        &f.owner,
        &InvoiceFilter {
            text: "INV".into(),
            ..Default::default()
        },
        NOW,
    )
    .unwrap();
    assert_eq!(by_text.len(), 2);
    healthy(&f);
}

#[test]
fn day_fix_a_cashier_without_view_sales_still_sees_every_bill_of_the_open_shift() {
    let f = fx();
    let m = medicine(&f, "DAY-Cash", "TABLET", 0, false);
    stock(&f, m, &[("DAY-2", "12/30", 100, 10, 100, 200)]);
    let c = staff(&f, "day.cash", r#"{"pos_sale":true}"#);
    f.clock.set(EVENING);
    open(&f, &c);
    sell(&f, &c, sale(vec![line(m, 1)])).unwrap();
    f.clock.set(NIGHT);
    sell(&f, &c, sale(vec![line(m, 1)])).unwrap();
    f.clock.set(NOW);
    let mine = reports::invoice_list(&f.ctx, &c, &InvoiceFilter::default(), NOW).unwrap();
    assert_eq!(
        mine.len(),
        2,
        "a shift that spans midnight keeps all its bills in the cashier's own list"
    );
}

#[test]
fn day_fix_sales_report_blank_range_is_the_shop_today() {
    let (f, _) = two_bills();
    let r = reports::sales_report(&f.ctx, &f.owner, "", "", NOW).unwrap();
    assert_eq!((r.from.as_str(), r.to.as_str()), ("2026-12-10", "2026-12-10"));
    assert_eq!(r.total.bills, 1);
    // Blank To = today; blank From = the same day as To.
    let r = reports::sales_report(&f.ctx, &f.owner, "2026-12-09", "", NOW).unwrap();
    assert_eq!((r.from.as_str(), r.to.as_str(), r.total.bills), ("2026-12-09", "2026-12-10", 2));
    let r = reports::sales_report(&f.ctx, &f.owner, "", "2026-12-09", NOW).unwrap();
    assert_eq!((r.from.as_str(), r.to.as_str(), r.total.bills), ("2026-12-09", "2026-12-09", 1));
}

#[test]
fn day_fix_resolve_days_covers_the_first_of_the_month_and_the_year_end() {
    let f = fx(); // Asia/Karachi
    let c = &f.ctx.conn;
    let r = |from: &str, to: &str, now: &str, ms: bool| reports::resolve_days(c, from, to, now, ms).unwrap();
    // 18:59:59 UTC on 31 Dec is still 31 Dec (23:59:59 PKT); one second later it is 1 Jan (00:00:00 PKT).
    assert_eq!(r("", "", "2026-12-31 18:59:59", true), ("2026-12-01".into(), "2026-12-31".into()));
    assert_eq!(r("", "", "2026-12-31 19:00:00", true), ("2027-01-01".into(), "2027-01-01".into()));
    assert_eq!(r("", "", "2026-12-31 19:00:00", false), ("2027-01-01".into(), "2027-01-01".into()));
    // Explicit values are kept; blank To is today; blank From is the first of To's month (month mode) or To itself.
    assert_eq!(
        r("2026-11-15", "2026-11-20", "2026-12-09 19:55:00", true),
        ("2026-11-15".into(), "2026-11-20".into())
    );
    assert_eq!(
        r("2026-11-15", "", "2026-12-09 19:55:00", true),
        ("2026-11-15".into(), "2026-12-10".into())
    );
    assert_eq!(
        r("", "2026-11-20", "2026-12-09 19:55:00", true),
        ("2026-11-01".into(), "2026-11-20".into())
    );
    assert_eq!(
        r("", "2026-11-20", "2026-12-09 19:55:00", false),
        ("2026-11-20".into(), "2026-11-20".into())
    );
    // Garbage is still refused.
    assert!(reports::resolve_days(c, "12/09/2026", "", "2026-12-09 19:55:00", false).is_err());
}

#[test]
fn day_fix_a_different_shop_zone_moves_the_day_cut_not_the_stored_time() {
    let (f, _) = two_bills();
    shift::close(&f.ctx, &f.owner, &CloseInput::default(), NOW).unwrap();
    // Dubai is UTC+4: 19:51 UTC is 23:51 on 9 Dec, and 19:55 UTC is still 9 Dec.
    settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Dubai", NOW).unwrap();
    let blank = reports::invoice_list(&f.ctx, &f.owner, &InvoiceFilter::default(), NOW).unwrap();
    assert_eq!(blank.len(), 2, "both bills are 9 Dec in Dubai, and 9 Dec is the shop's today");
    assert!(blank.iter().all(|r| r.local_date == "2026-12-09"));
    let r = reports::sales_report(&f.ctx, &f.owner, "", "", NOW).unwrap();
    assert_eq!((r.from.as_str(), r.to.as_str(), r.total.bills), ("2026-12-09", "2026-12-09", 2));
}
