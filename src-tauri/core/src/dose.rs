//! TS01 Prescription & Course Calculator (Blueprint 4). Integer math only: doses are counted in halves (0.5 tab)
//! and liquid volumes in tenths of a ml, so `0.5-0-0.5` and `2.5ml BD` never touch floating point.
//! Tablets, capsules, vials, drips and other countable forms give EA; liquids (`SYRUP`, `DROPS`) give whole
//! bottles = ceil(total_ml / ml_per_bottle). The schedule prints in English, or English + Roman Urdu.
use crate::{CoreError, Result};
use serde::Serialize;

const MAX_DAYS: i64 = 366;
const LIQUID_FORMS: [&str; 2] = ["SYRUP", "DROPS"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shape {
    /// Morning/noon/(evening)/night slots, each in halves.
    Slots(Vec<i64>),
    /// `n` doses a day of one unit each; `label` is the code typed (Q8H, BD, TDS, OD, QID).
    Freq {
        per_day: i64,
        every_hours: Option<i64>,
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    shape: Shape,
    /// Liquid dose size in tenths of a ml (`5ml` = 50), `None` for countable forms.
    ml_tenths: Option<i64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DoseResult {
    pub days_supply: i64,
    /// EA to sell (bottles for liquids).
    pub qty_ea: i64,
    /// Liquids only: total ml the course needs (rounded up to a whole ml).
    pub total_ml: i64,
    pub schedule_en: String,
    pub schedule_roman_ur: String,
}

fn bad(msg: &str) -> CoreError {
    CoreError::Invalid(msg.into())
}

/// "1" -> 2, "0.5" -> 1, "1.5" -> 3 (halves). Max 20 units per slot.
fn halves(s: &str) -> Result<i64> {
    let s = s.trim();
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, f),
        None => (s, ""),
    };
    let w: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| bad("dose amounts are numbers like 1, 0.5 or 1.5"))?
    };
    let half = match frac {
        "" | "0" => 0,
        "5" => 1,
        _ => return Err(bad("dose amounts can only be whole or half (0.5)")),
    };
    if !whole.chars().all(|c| c.is_ascii_digit()) || w > 20 {
        return Err(bad("dose amounts are numbers like 1, 0.5 or 1.5"));
    }
    Ok(w * 2 + half)
}

fn fmt_halves(h: i64) -> String {
    if h % 2 == 0 {
        format!("{}", h / 2)
    } else {
        format!("{}.5", h / 2)
    }
}

/// "5ml" -> 50, "2.5ML" -> 25 (tenths of a ml).
fn ml_tenths(s: &str) -> Result<i64> {
    let lower = s.to_ascii_lowercase();
    let num = lower.strip_suffix("ml").ok_or_else(|| bad("liquid doses look like 5ml 1-1-1"))?;
    let (w, f) = num.split_once('.').unwrap_or((num, ""));
    if w.is_empty() || !w.chars().all(|c| c.is_ascii_digit()) || f.len() > 1 || !f.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad("liquid doses look like 5ml 1-1-1 or 2.5ml BD"));
    }
    let w: i64 = w.parse().map_err(|_| bad("liquid dose is too large"))?;
    let t = w * 10 + if f.is_empty() { 0 } else { f.parse::<i64>().unwrap_or(0) };
    if t == 0 || t > 1000 {
        return Err(bad("liquid dose must be between 0.1 and 100 ml"));
    }
    Ok(t)
}

pub fn parse_pattern(raw: &str) -> Result<Pattern> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(bad("enter a dose pattern such as 1-0-1"));
    }
    let mut parts = s.split_whitespace();
    let first = parts.next().unwrap_or_default();
    let (ml, rest) = if first.to_ascii_lowercase().ends_with("ml") {
        let r: Vec<&str> = parts.collect();
        if r.len() != 1 {
            return Err(bad("liquid doses look like 5ml 1-1-1"));
        }
        (Some(ml_tenths(first)?), r[0].to_string())
    } else {
        if parts.next().is_some() {
            return Err(bad("unknown dose pattern"));
        }
        (None, first.to_string())
    };
    let code = rest.to_ascii_uppercase();
    let freq = |per_day: i64, every: Option<i64>| Shape::Freq {
        per_day,
        every_hours: every,
        code: code.clone(),
    };
    let shape = match code.as_str() {
        "OD" => freq(1, None),
        "BD" => freq(2, None),
        "TDS" => freq(3, None),
        "QID" => freq(4, None),
        c if c.starts_with('Q') && c.ends_with('H') => {
            let n: i64 = c[1..c.len() - 1].parse().map_err(|_| bad("use Q4H, Q6H, Q8H, Q12H or Q24H"))?;
            if !(n > 0 && 24 % n == 0 && n >= 4) {
                return Err(bad("use Q4H, Q6H, Q8H, Q12H or Q24H"));
            }
            freq(24 / n, Some(n))
        }
        _ => {
            let slots = code.split('-').map(halves).collect::<Result<Vec<_>>>()?;
            if !(2..=4).contains(&slots.len()) {
                return Err(bad("slot patterns have 2 to 4 parts, like 1-0-1"));
            }
            if slots.iter().all(|h| *h == 0) {
                return Err(bad("the dose pattern is all zero"));
            }
            Shape::Slots(slots)
        }
    };
    Ok(Pattern { shape, ml_tenths: ml })
}

/// `5D`, `1W`, `2W`, `1M` (30 days), `6M`, or plain days (`10`, `10D`). Returns days.
pub fn parse_duration(raw: &str) -> Result<i64> {
    let s = raw.trim().to_ascii_uppercase();
    let (num, mult) = match s.chars().last() {
        Some('D') => (&s[..s.len() - 1], 1),
        Some('W') => (&s[..s.len() - 1], 7),
        Some('M') => (&s[..s.len() - 1], 30),
        Some(c) if c.is_ascii_digit() => (s.as_str(), 1),
        _ => return Err(bad("duration looks like 5D, 1W, 2W, 1M or a number of days")),
    };
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) || num.len() > 4 {
        return Err(bad("duration looks like 5D, 1W, 2W, 1M or a number of days"));
    }
    let days = num.parse::<i64>().map_err(|_| bad("duration is too long"))? * mult;
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(bad("duration must be between 1 day and 1 year"));
    }
    Ok(days)
}

impl Pattern {
    /// Units per day in halves (one unit = one tablet / vial / measured liquid dose).
    fn halves_per_day(&self) -> i64 {
        match &self.shape {
            Shape::Slots(s) => s.iter().sum(),
            Shape::Freq { per_day, .. } => per_day * 2,
        }
    }
}

fn unit_text(p: &Pattern, h: i64) -> String {
    match p.ml_tenths {
        Some(t) => {
            let tenths = t * h / 2 + if (t * h) % 2 == 0 { 0 } else { 1 };
            if tenths % 10 == 0 {
                format!("{}ml", tenths / 10)
            } else {
                format!("{}.{}ml", tenths / 10, tenths % 10)
            }
        }
        None => fmt_halves(h),
    }
}

fn schedules(p: &Pattern, days: i64) -> (String, String) {
    let (en, ur) = match &p.shape {
        Shape::Slots(s) => {
            let (en_names, ur_names): (&[&str], &[&str]) = match s.len() {
                2 => (&["Morning", "Night"], &["Subah", "Raat"]),
                3 => (&["Morning", "Noon", "Night"], &["Subah", "Dopahar", "Raat"]),
                _ => (&["Morning", "Noon", "Evening", "Night"], &["Subah", "Dopahar", "Shaam", "Raat"]),
            };
            let join = |names: &[&str]| {
                s.iter()
                    .zip(names)
                    .map(|(h, n)| format!("{n} {}", if *h == 0 { "0".into() } else { unit_text(p, *h) }))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            (join(en_names), join(ur_names))
        }
        Shape::Freq {
            per_day,
            every_hours,
            code,
        } => {
            let u = unit_text(p, 2);
            match every_hours {
                Some(n) => (format!("{u} every {n} hours ({code})"), format!("Har {n} ghante {u}")),
                None => {
                    let en = match per_day {
                        1 => "once a day".to_string(),
                        2 => "twice a day".to_string(),
                        3 => "three times a day".to_string(),
                        n => format!("{n} times a day"),
                    };
                    (format!("{u} {en} ({code})"), format!("Din mein {per_day} baar {u}"))
                }
            }
        }
    };
    // ASCII only: thermal printers use a Latin code page.
    (format!("{en} - {days} Days"), format!("{ur} - {days} din / {days} Days"))
}

/// Course quantity for one medicine. `dosage_form` and `ml_per_bottle` come from the medicine master.
pub fn calculate(pattern: &str, duration: &str, dosage_form: &str, ml_per_bottle: i64) -> Result<DoseResult> {
    let p = parse_pattern(pattern)?;
    let days = parse_duration(duration)?;
    let liquid = LIQUID_FORMS.contains(&dosage_form);
    let hpd = p.halves_per_day();
    let total_halves = hpd.checked_mul(days).ok_or_else(|| bad("course is too large"))?;
    let (qty, total_ml) = match (liquid, p.ml_tenths) {
        (true, Some(t)) => {
            if ml_per_bottle < 1 {
                return Err(bad("this liquid has no ml per bottle in the Drug Master"));
            }
            // total tenths = t * halves / 2, rounded up
            let num = t.checked_mul(total_halves).ok_or_else(|| bad("course is too large"))?;
            let tenths = (num + 1) / 2;
            let ml = (tenths + 9) / 10;
            let per_bottle = ml_per_bottle * 10;
            ((tenths + per_bottle - 1) / per_bottle, ml)
        }
        (true, None) => return Err(bad("liquids need the dose in ml, like 5ml 1-1-1")),
        (false, Some(_)) => return Err(bad("ml doses are only for syrups and drops")),
        (false, None) => ((total_halves + 1) / 2, 0),
    };
    let (en, ur) = schedules(&p, days);
    Ok(DoseResult {
        days_supply: days,
        qty_ea: qty,
        total_ml,
        schedule_en: en,
        schedule_roman_ur: ur,
    })
}
