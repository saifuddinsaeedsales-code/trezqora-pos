//! Expiry and local-date rules (Blueprint 1.1): `MM/YY` is stored as the last day of that month;
//! expiry and FEFO checks use the local date of `app_settings.timezone`, never the UTC date.
use crate::util::{fmt_ts, parse_ts};
use crate::{CoreError, Result};
use chrono::{Datelike, Duration, NaiveDate};

fn bad(raw: &str) -> CoreError {
    CoreError::Invalid(format!("expiry \"{raw}\" must be MM/YY, MM/YYYY or YYYY-MM-DD"))
}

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

/// Fixed UTC offset in seconds for the supported `app_settings.timezone` values.
/// Pakistan has observed no daylight saving since 2009, so `Asia/Karachi` is a fixed +05:00.
pub fn tz_offset_secs(tz: &str) -> Result<i64> {
    match tz {
        "Asia/Karachi" => Ok(5 * 3600),
        "UTC" | "Etc/UTC" => Ok(0),
        _ => Err(CoreError::Invalid(format!("unsupported timezone: {tz}"))),
    }
}

/// Local calendar date (`YYYY-MM-DD`) for a UTC timestamp.
pub fn local_date(now_utc: &str, tz: &str) -> Result<String> {
    let t = parse_ts(now_utc)? + Duration::seconds(tz_offset_secs(tz)?);
    Ok(fmt_ts(t)[..10].to_string())
}

/// Local date using the configured timezone.
pub fn local_today(conn: &rusqlite::Connection, now_utc: &str) -> Result<String> {
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    local_date(now_utc, &tz)
}
