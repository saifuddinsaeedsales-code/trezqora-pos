//! Money and percentage parsing for the importer and forms (Blueprint 1.1).
//! Money is integer paisa (`i64`), percentages are basis points. Decimal text is parsed digit by digit, never
//! through a float. Rounding is half up on the first dropped digit (values are never negative here).
//! All arithmetic is checked: overflow is an error, never a wrap.
use crate::{CoreError, Result};

fn invalid(what: &str, raw: &str, why: &str) -> CoreError {
    CoreError::Invalid(format!("{what} \"{raw}\": {why}"))
}

/// Parses an unsigned decimal (`123`, `123.4`, `0.125`) into an integer scaled by `10^scale`, rounding half up
/// on the first dropped digit. Rejects signs, exponents, commas, spaces inside, and empty text.
pub fn parse_decimal_scaled(raw: &str, scale: u32, what: &str) -> Result<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(invalid(what, raw, "value is empty"));
    }
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i, f),
        None => (s, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(invalid(what, raw, "not a number"));
    }
    let digits_only = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    if !digits_only(int_part) || !digits_only(frac_part) {
        return Err(invalid(
            what,
            raw,
            "use plain digits with an optional '.' (no commas, signs or letters)",
        ));
    }
    let overflow = || invalid(what, raw, "number is too large");
    let factor = 10i64.checked_pow(scale).ok_or_else(overflow)?;
    let mut whole: i64 = 0;
    for b in int_part.bytes() {
        whole = whole
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(b - b'0')))
            .ok_or_else(overflow)?;
    }
    let mut value = whole.checked_mul(factor).ok_or_else(overflow)?;
    let frac = frac_part.as_bytes();
    let mut place = factor;
    for i in 0..scale as usize {
        place /= 10;
        let d = frac.get(i).map_or(0, |b| i64::from(b - b'0'));
        value = value.checked_add(d.checked_mul(place).ok_or_else(overflow)?).ok_or_else(overflow)?;
    }
    if let Some(next) = frac.get(scale as usize) {
        if *next >= b'5' {
            value = value.checked_add(1).ok_or_else(overflow)?;
        }
    }
    Ok(value)
}

/// `"12.345"` PKR -> 1235 paisa (half up).
pub fn parse_pkr_to_paisa(raw: &str) -> Result<i64> {
    parse_decimal_scaled(raw, 2, "amount")
}

/// `"17.5"` percent -> 1750 basis points (half up). Must be 0..=100 %.
pub fn parse_percent_to_bp(raw: &str) -> Result<i64> {
    let bp = parse_decimal_scaled(raw, 2, "percent")?;
    if bp > 10_000 {
        return Err(invalid("percent", raw, "must be between 0 and 100"));
    }
    Ok(bp)
}

/// 123456 -> "1234.56" (display/export only; the UI does its own formatting).
pub fn format_paisa(paisa: i64) -> String {
    let sign = if paisa < 0 { "-" } else { "" };
    let a = paisa.unsigned_abs();
    format!("{sign}{}.{:02}", a / 100, a % 100)
}

/// `a * b` with overflow reported as an error.
pub fn mul(a: i64, b: i64, what: &str) -> Result<i64> {
    a.checked_mul(b).ok_or_else(|| CoreError::Invalid(format!("{what} is too large")))
}

/// `a + b` with overflow reported as an error.
pub fn add(a: i64, b: i64, what: &str) -> Result<i64> {
    a.checked_add(b).ok_or_else(|| CoreError::Invalid(format!("{what} is too large")))
}

/// Upper bound for a single amount typed at the counter (PKR 100 billion); keeps every product inside i64.
pub const MAX_PAISA: i64 = 10_000_000_000_000;

/// `n / d` rounded half up, for `n >= 0`, `d > 0` (Blueprint 1.1: line discount, tax, refunds).
pub fn div_half_up(n: i128, d: i128, what: &str) -> Result<i64> {
    if n < 0 || d <= 0 {
        return Err(CoreError::Invalid(format!("{what}: negative amount")));
    }
    let q = n / d + if (n % d) * 2 >= d { 1 } else { 0 };
    i64::try_from(q).map_err(|_| CoreError::Invalid(format!("{what} is too large")))
}

/// Difference that brings `paisa` to the nearest whole rupee (50 paisa rounds up). Result is in -49..=50.
pub fn rupee_rounding_diff(paisa: i64) -> i64 {
    let r = paisa.rem_euclid(100);
    if r >= 50 {
        100 - r
    } else {
        -r
    }
}
