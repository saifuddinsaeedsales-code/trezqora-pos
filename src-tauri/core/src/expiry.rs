//! Expiry and local-date rules (Blueprint 1.1): `MM/YY` is stored as the last day of that month;
//! expiry and FEFO checks use the local date of `app_settings.timezone`, never the UTC date.
use crate::util::{fmt_ts, parse_ts};
use crate::{CoreError, Result};
use chrono::{Datelike, Duration, NaiveDate};

fn bad(raw: &str) -> CoreError {
    CoreError::Invalid(format!("expiry \"{raw}\" must be MM/YY, MM/YYYY or YYYY-MM-DD"))
}

/// EA-24: the screen's near-expiry warning level in days (TX01 "Near expiry (30 days)", TI02 red band). Fixed, not a
/// setting. With `app_settings.block_near_expiry_sale` ON the POS does not sell stock with this many days or fewer left.
pub const NEAR_EXPIRY_WARN_DAYS: i64 = 30;

/// Last calendar day of a month (handles leap years).
pub fn last_day_of_month(year: i32, month: u32) -> Result<NaiveDate> {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .filter(|_| (1..=12).contains(&month))
        .ok_or_else(|| CoreError::Invalid(format!("invalid month {month}/{year}")))
}

/// `MM/YY` or `MM/YYYY` -> last day of that month; `YYYY-MM-DD` -> that date (validated). Returns `YYYY-MM-DD`.
pub fn parse_expiry(raw: &str) -> Result<String> {
    let s = raw.trim();
    if let Some((m, y)) = s.split_once('/') {
        let (m, y) = (m.trim(), y.trim());
        if m.is_empty() || m.len() > 2 || !m.bytes().all(|b| b.is_ascii_digit()) || !y.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad(raw));
        }
        let month: u32 = m.parse().map_err(|_| bad(raw))?;
        let year: i32 = match y.len() {
            2 => 2000 + y.parse::<i32>().map_err(|_| bad(raw))?,
            4 => y.parse().map_err(|_| bad(raw))?,
            _ => return Err(bad(raw)),
        };
        if !(1..=12).contains(&month) {
            return Err(bad(raw));
        }
        return Ok(last_day_of_month(year, month)?.format("%Y-%m-%d").to_string());
    }
    if s.len() == 10 {
        let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad(raw))?;
        if d.year() < 2000 || d.year() > 2200 {
            return Err(bad(raw));
        }
        return Ok(d.format("%Y-%m-%d").to_string());
    }
    Err(bad(raw))
}

/// IANA zones the app accepts, each with its fixed UTC offset in seconds. Days, FEFO and expiry are computed with a
/// fixed offset (no tz database is bundled and none may be added without approval), so only zones that currently
/// observe NO daylight saving are listed; Pakistan has had none since 2009. Zones with DST (Europe/*, America/*) are
/// refused with an explicit message rather than silently computed wrong. Exact names, no aliases or wildcards.
pub const FIXED_ZONES: &[(&str, i64)] = &[
    ("Asia/Karachi", 5 * 3600),
    ("UTC", 0),
    ("Etc/UTC", 0),
    ("Asia/Dubai", 4 * 3600),
    ("Asia/Muscat", 4 * 3600),
    ("Asia/Riyadh", 3 * 3600),
    ("Asia/Kuwait", 3 * 3600),
    ("Asia/Qatar", 3 * 3600),
    ("Asia/Bahrain", 3 * 3600),
    ("Asia/Baghdad", 3 * 3600),
    ("Asia/Kabul", 4 * 3600 + 1800),
    ("Asia/Tashkent", 5 * 3600),
    ("Asia/Kolkata", 5 * 3600 + 1800),
    ("Asia/Colombo", 5 * 3600 + 1800),
    ("Asia/Kathmandu", 5 * 3600 + 2700),
    ("Asia/Dhaka", 6 * 3600),
    ("Asia/Bangkok", 7 * 3600),
    ("Asia/Jakarta", 7 * 3600),
    ("Asia/Singapore", 8 * 3600),
    ("Asia/Kuala_Lumpur", 8 * 3600),
    ("Asia/Manila", 8 * 3600),
    ("Asia/Hong_Kong", 8 * 3600),
    ("Asia/Shanghai", 8 * 3600),
    ("Africa/Nairobi", 3 * 3600),
    ("Africa/Lagos", 3600),
    ("Africa/Johannesburg", 2 * 3600),
];

/// Fixed UTC offset in seconds for a supported `app_settings.timezone` value.
pub fn tz_offset_secs(tz: &str) -> Result<i64> {
    FIXED_ZONES
        .iter()
        .find(|(n, _)| *n == tz)
        .map(|(_, o)| *o)
        .ok_or_else(|| CoreError::Invalid(format!("unsupported timezone: {tz}")))
}

/// Local calendar date (`YYYY-MM-DD`) for a UTC timestamp.
pub fn local_date(now_utc: &str, tz: &str) -> Result<String> {
    let t = parse_ts(now_utc)? + Duration::seconds(tz_offset_secs(tz)?);
    Ok(fmt_ts(t)[..10].to_string())
}

/// Shop-local `YYYY-MM-DD HH:MM:SS` for a UTC timestamp (display only; stored values stay UTC).
pub fn local_datetime(now_utc: &str, tz: &str) -> Result<String> {
    Ok(fmt_ts(parse_ts(now_utc)? + Duration::seconds(tz_offset_secs(tz)?)))
}

/// Local date using the configured timezone.
pub fn local_today(conn: &rusqlite::Connection, now_utc: &str) -> Result<String> {
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    local_date(now_utc, &tz)
}
