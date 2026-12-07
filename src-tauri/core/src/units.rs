//! Unit conversion engine: Box -> Strip -> EA (Blueprint 4 TD01, `UOM = EA`), plus liquid bottles.
//! Integer math only; every multiply/add is checked so overflow is an error, never a wrap.
//!
//! Rounding and remainder rules (explicit, nothing is ever fractional):
//! - `split_ea` is exact: `ea = boxes * ea_per_box + strips * ea_per_strip + loose_ea`, with
//!   `strips < strips_per_box` and `loose_ea < ea_per_strip`. `to_ea(split_ea(x)) == x` for every valid x.
//! - `Rounding::Exact` refuses any remainder (error).
//! - `Rounding::Floor` returns whole units and the leftover EA (`remainder_ea` = EA not covered, >= 0).
//! - `Rounding::Ceil` returns enough whole units to cover the EA and the surplus (`remainder_ea` = extra EA included, >= 0).
use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};

/// Upper bound for EA in one box: keeps every later `qty * price` far from i64 limits.
pub const MAX_EA_PER_BOX: i64 = 100_000;
/// Upper bound for one bottle size in ml.
pub const MAX_ML_PER_BOTTLE: i64 = 100_000;

fn overflow() -> CoreError {
    CoreError::Invalid("quantity is too large".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    pub strips_per_box: i64,
    pub ea_per_strip: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PackQty {
    pub boxes: i64,
    pub strips: i64,
    pub ea: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Unit {
    Ea,
    Strip,
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    Exact,
    Floor,
    Ceil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct UnitQty {
    pub count: i64,
    /// Floor: EA left over (not covered). Ceil: EA of surplus. Exact: always 0.
    pub remainder_ea: i64,
}

impl Pack {
    pub fn new(strips_per_box: i64, ea_per_strip: i64) -> Result<Self> {
        if strips_per_box < 1 || ea_per_strip < 1 {
            return Err(CoreError::Invalid("strips per box and EA per strip must be at least 1".into()));
        }
        let per_box = strips_per_box.checked_mul(ea_per_strip).ok_or_else(overflow)?;
        if per_box > MAX_EA_PER_BOX {
            return Err(CoreError::Invalid(format!("a box cannot hold more than {MAX_EA_PER_BOX} EA")));
        }
        Ok(Pack {
            strips_per_box,
            ea_per_strip,
        })
    }

    pub fn ea_per_box(&self) -> i64 {
        // Bounded by MAX_EA_PER_BOX in `new`, so this cannot overflow.
        self.strips_per_box * self.ea_per_strip
    }

    /// EA in one unit.
    pub fn ea_per(&self, unit: Unit) -> i64 {
        match unit {
            Unit::Ea => 1,
            Unit::Strip => self.ea_per_strip,
            Unit::Box => self.ea_per_box(),
        }
    }

    /// Mixed quantity to EA. Every part must be >= 0.
    pub fn to_ea(&self, q: PackQty) -> Result<i64> {
        if q.boxes < 0 || q.strips < 0 || q.ea < 0 {
            return Err(CoreError::Invalid("quantities cannot be negative".into()));
        }
        let b = q.boxes.checked_mul(self.ea_per_box()).ok_or_else(overflow)?;
        let s = q.strips.checked_mul(self.ea_per_strip).ok_or_else(overflow)?;
        b.checked_add(s).and_then(|v| v.checked_add(q.ea)).ok_or_else(overflow)
    }

    /// EA to the largest boxes, then strips, then loose EA (exact, no rounding).
    pub fn split_ea(&self, ea: i64) -> Result<PackQty> {
        if ea < 0 {
            return Err(CoreError::Invalid("quantities cannot be negative".into()));
        }
        let per_box = self.ea_per_box();
        let rest = ea % per_box;
        Ok(PackQty {
            boxes: ea / per_box,
            strips: rest / self.ea_per_strip,
            ea: rest % self.ea_per_strip,
        })
    }

    /// EA to a whole count of one unit with an explicit rounding rule.
    pub fn from_ea(&self, ea: i64, unit: Unit, rounding: Rounding) -> Result<UnitQty> {
        if ea < 0 {
            return Err(CoreError::Invalid("quantities cannot be negative".into()));
        }
        let per = self.ea_per(unit);
        let (whole, rem) = (ea / per, ea % per);
        match rounding {
            Rounding::Exact if rem != 0 => Err(CoreError::Invalid(format!(
                "{ea} EA is not a whole number of {} ({rem} EA left over)",
                unit_name(unit)
            ))),
            Rounding::Exact | Rounding::Floor => Ok(UnitQty {
                count: whole,
                remainder_ea: rem,
            }),
            Rounding::Ceil if rem == 0 => Ok(UnitQty {
                count: whole,
                remainder_ea: 0,
            }),
            Rounding::Ceil => Ok(UnitQty {
                count: whole.checked_add(1).ok_or_else(overflow)?,
                remainder_ea: per - rem,
            }),
        }
    }

    /// Count of a unit to EA (checked).
    pub fn units_to_ea(&self, count: i64, unit: Unit) -> Result<i64> {
        if count < 0 {
            return Err(CoreError::Invalid("quantities cannot be negative".into()));
        }
        count.checked_mul(self.ea_per(unit)).ok_or_else(overflow)
    }
}

fn unit_name(u: Unit) -> &'static str {
    match u {
        Unit::Ea => "EA",
        Unit::Strip => "strips",
        Unit::Box => "boxes",
    }
}

/// Liquids: bottles needed to supply `total_ml` (always rounds up; a part bottle is a whole bottle).
pub fn bottles_for_ml(total_ml: i64, ml_per_bottle: i64) -> Result<i64> {
    if ml_per_bottle < 1 {
        return Err(CoreError::Invalid("ml per bottle must be greater than 0".into()));
    }
    if total_ml < 0 {
        return Err(CoreError::Invalid("quantities cannot be negative".into()));
    }
    let q = total_ml / ml_per_bottle;
    if total_ml % ml_per_bottle == 0 {
        Ok(q)
    } else {
        q.checked_add(1).ok_or_else(overflow)
    }
}

/// Barcode pack label -> EA added per scan. The multiplier is derived from the pack, never typed by hand.
pub fn barcode_multiplier(label: &str, pack: Pack) -> Result<i64> {
    match label {
        "UNIT" => Ok(1),
        "STRIP" => Ok(pack.ea_per(Unit::Strip)),
        "BOX" => Ok(pack.ea_per(Unit::Box)),
        _ => Err(CoreError::Invalid("barcode label must be UNIT, STRIP or BOX".into())),
    }
}
