//! Shop-local time on everything the user sees (red first). Display only: stored values stay UTC.
//! 19:30 UTC is 00:30 the next day in Karachi (+5) and 23:30 the same day in Dubai (+4). Synthetic data only.
use crate::expiry::local_datetime;
use crate::po;
use crate::settings;
use crate::shift::{self, CloseInput};
use crate::tests_stage2::{fx, OWNER_PIN};
use crate::tests_stage3::{approved_po, line, medicine, supplier};
use crate::tests_stage4::open;

const NIGHT: &str = "2026-12-09 19:30:00";

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn local_time_karachi_and_dubai_near_local_midnight() {
    assert_eq!(local_datetime(NIGHT, "Asia/Karachi").unwrap(), "2026-12-10 00:30:00");
    assert_eq!(local_datetime(NIGHT, "Asia/Dubai").unwrap(), "2026-12-09 23:30:00");
    assert_eq!(local_datetime(NIGHT, "UTC").unwrap(), NIGHT);
    assert_eq!(
        local_datetime("2026-12-31 19:00:00", "Asia/Karachi").unwrap(),
        "2027-01-01 00:00:00"
    );
    assert_eq!(
        local_datetime("2026-12-31 18:59:59", "Asia/Karachi").unwrap(),
        "2026-12-31 23:59:59"
    );
    assert_eq!(local_datetime(NIGHT, "Asia/Kolkata").unwrap(), "2026-12-10 01:00:00");
    assert!(
        local_datetime(NIGHT, "Europe/London").is_err(),
        "unknown zones are refused, never guessed"
    );
    assert!(local_datetime("garbage", "Asia/Karachi").is_err());
}

#[test]
fn local_time_status_carries_the_shop_timezone() {
    let f = fx();
    assert_eq!(f.ctx.status_at(NIGHT).shop_timezone, "Asia/Karachi");
    settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Dubai", NIGHT).unwrap();
    assert_eq!(f.ctx.status_at(NIGHT).shop_timezone, "Asia/Dubai");
}

#[test]
fn local_time_closing_slip_is_shop_local_not_utc() {
    let f = fx();
    f.clock.set(NIGHT);
    open(&f, &f.owner);
    let r = shift::close(&f.ctx, &f.owner, &CloseInput::default(), NIGHT).unwrap();
    let text = |f: &crate::tests_stage2::Fx| {
        shift::closing_slip(&f.ctx.conn, &r)
            .unwrap()
            .lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let karachi = text(&f);
    assert!(karachi.contains(&format!("SHIFT-{}  2026-12-10 00:30", r.shift_id)), "{karachi}");
    assert!(!karachi.contains("UTC"), "{karachi}");
    settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Dubai", NIGHT).unwrap();
    let dubai = text(&f);
    assert!(dubai.contains(&format!("SHIFT-{}  2026-12-09 23:30", r.shift_id)), "{dubai}");
    assert!(!dubai.contains("UTC"), "{dubai}");
}

#[test]
fn local_time_purchase_order_pdf_date_is_shop_local_not_utc() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let m = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let mut p = approved_po(&f, sup, vec![line(m, 10, 0, 150)]);
    p.approved_at = Some(NIGHT.to_string());
    let pdf = po::render_pdf(&f.ctx.conn, &p).unwrap();
    assert!(contains(&pdf, "Date: 2026-12-10 00:30"), "Karachi date line missing");
    assert!(!contains(&pdf, "(UTC)"), "the PDF must not label times as UTC");
    f.ctx
        .conn
        .execute("UPDATE app_settings SET timezone = 'Asia/Dubai' WHERE id = 1", [])
        .unwrap();
    let pdf = po::render_pdf(&f.ctx.conn, &p).unwrap();
    assert!(contains(&pdf, "Date: 2026-12-09 23:30"), "Dubai date line missing");
}
