//! R2-A (LD-3): signed per-client entitlements. One installer, many clients: the vendor signs a small `ent` block
//! inside the licence payload; this build reads it at every boot (the whole payload is re-verified, never trusted
//! from the database), applies it and enforces the licensed modules in Rust. Contract and test vectors:
//! `docs/ENTITLEMENT_CONTRACT.md` and `core/testdata/entitlement_vectors.json`.
//!
//! What this build honours (everything else is refused with a reason, never silently ignored):
//! * mode `PK`, currency `PKR`, tax mode `INCLUSIVE` (R2-B/R2-C are on hold; the contract already defines the other values);
//! * time zones Asia/Karachi, Asia/Dubai, Asia/Riyadh (fixed offsets, no daylight saving, no timezone dependency);
//! * modules POS, INVENTORY, PURCHASING, FINANCE, MULTI_COUNTER (enforced where a posting path exists today),
//!   CONTROLLED_DRUGS (defined, not gated yet), FBR (gates only switching it on; see tv::set_compliance), REPORTS_HUB, ADVISORY, BRANCH_SYNC (defined for later stages).
//!
//! Entitlement is deterrence, not DRM (Blueprint section 2): a patched binary can bypass it.
use crate::audit::{self, Env};
use crate::license::{LicenseError, LicenseInfo};
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Module {
    Pos,
    Inventory,
    Purchasing,
    Finance,
    ReportsHub,
    Advisory,
    MultiCounter,
    BranchSync,
    ControlledDrugs,
    Fbr,
}

pub const ALL_MODULES: [Module; 10] = [
    Module::Pos,
    Module::Inventory,
    Module::Purchasing,
    Module::Finance,
    Module::ReportsHub,
    Module::Advisory,
    Module::MultiCounter,
    Module::BranchSync,
    Module::ControlledDrugs,
    Module::Fbr,
];

/// Every module that exists in the product today. A key without an `ent` block gets exactly these.
pub const LEGACY_MODULES: [Module; 7] = [
    Module::Pos,
    Module::Inventory,
    Module::Purchasing,
    Module::Finance,
    Module::MultiCounter,
    Module::ControlledDrugs,
    Module::Fbr,
];

/// Time zones the contract allows today: Pakistan, UAE and KSA (fixed offsets, no daylight saving).
pub const CONTRACT_TIMEZONES: [&str; 3] = ["Asia/Karachi", "Asia/Dubai", "Asia/Riyadh"];

pub const LEGACY_PROFILE: &str = "PK|PKR|INCLUSIVE";

/// Largest signed payload accepted (bytes). Applies to every key; legacy payloads are about 300 bytes.
pub const MAX_PAYLOAD_BYTES: usize = 4096;

const KNOWN_MODES: [&str; 2] = ["PK", "INTL"];
const KNOWN_CURRENCIES: [&str; 6] = ["PKR", "USD", "AED", "SAR", "GBP", "EUR"];
const KNOWN_TAX_MODES: [&str; 2] = ["INCLUSIVE", "EXCLUSIVE"];

impl Module {
    pub fn name(self) -> &'static str {
        match self {
            Module::Pos => "POS",
            Module::Inventory => "INVENTORY",
            Module::Purchasing => "PURCHASING",
            Module::Finance => "FINANCE",
            Module::ReportsHub => "REPORTS_HUB",
            Module::Advisory => "ADVISORY",
            Module::MultiCounter => "MULTI_COUNTER",
            Module::BranchSync => "BRANCH_SYNC",
            Module::ControlledDrugs => "CONTROLLED_DRUGS",
            Module::Fbr => "FBR",
        }
    }
    pub fn parse(s: &str) -> Option<Module> {
        ALL_MODULES.iter().copied().find(|m| m.name() == s)
    }
    /// Plain-English name for messages (English-only UI).
    pub fn label(self) -> &'static str {
        match self {
            Module::Pos => "Point of sale",
            Module::Inventory => "Inventory",
            Module::Purchasing => "Purchasing",
            Module::Finance => "Finance and Customer Credit",
            Module::ReportsHub => "Reports and analytics",
            Module::Advisory => "Advisory",
            Module::MultiCounter => "Multiple counters",
            Module::BranchSync => "Branch sync",
            Module::ControlledDrugs => "Controlled drugs",
            Module::Fbr => "FBR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entitlements {
    pub ev: u8,
    /// True when the licence carried an `ent` block; false for every legacy key.
    pub explicit: bool,
    pub mode: String,
    pub currency: String,
    pub tax_mode: String,
    /// Initial shop time zone applied at first run; empty for legacy keys (the default zone stays).
    pub timezone: String,
    pub max_branches: i64,
    pub modules: BTreeSet<Module>,
    pub unknown_modules: Vec<String>,
    pub features: BTreeMap<String, bool>,
}

impl Entitlements {
    pub fn legacy() -> Entitlements {
        Entitlements {
            ev: 0,
            explicit: false,
            mode: "PK".into(),
            currency: "PKR".into(),
            tax_mode: "INCLUSIVE".into(),
            timezone: String::new(),
            max_branches: 1,
            modules: LEGACY_MODULES.iter().copied().collect(),
            unknown_modules: Vec::new(),
            features: BTreeMap::new(),
        }
    }
    pub fn allows(&self, m: Module) -> bool {
        self.modules.contains(&m)
    }
    /// `MODE|CURRENCY|TAX_MODE`: what must be identical across the PCs of one shop and cannot change on an installation.
    pub fn profile(&self) -> String {
        format!("{}|{}|{}", self.mode, self.currency, self.tax_mode)
    }
    pub fn module_names(&self) -> Vec<String> {
        self.modules.iter().map(|m| m.name().to_string()).collect()
    }
}

/// What the UI may show (read-only). Rust still enforces every module on its own.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EntitlementView {
    pub explicit: bool,
    pub mode: String,
    pub currency: String,
    pub tax_mode: String,
    pub timezone: String,
    pub max_branches: i64,
    pub modules: Vec<String>,
    pub unknown_modules: Vec<String>,
}

impl Entitlements {
    pub fn view(&self) -> EntitlementView {
        EntitlementView {
            explicit: self.explicit,
            mode: self.mode.clone(),
            currency: self.currency.clone(),
            tax_mode: self.tax_mode.clone(),
            timezone: self.timezone.clone(),
            max_branches: self.max_branches,
            modules: self.module_names(),
            unknown_modules: self.unknown_modules.clone(),
        }
    }
}

fn invalid(m: impl Into<String>) -> LicenseError {
    LicenseError::EntitlementInvalid(m.into())
}

fn unsupported(m: impl Into<String>) -> LicenseError {
    LicenseError::EntitlementUnsupported(m.into())
}

fn text<'a>(o: &'a serde_json::Map<String, Value>, field: &str) -> std::result::Result<&'a str, LicenseError> {
    o.get(field)
        .ok_or_else(|| invalid(format!("`{field}` is missing")))?
        .as_str()
        .ok_or_else(|| invalid(format!("`{field}` must be text")))
}

/// Parses and validates the optional `ent` block of the exact signed payload bytes. A payload without `ent` (or
/// with `"ent": null`) is a legacy key and gets the legacy defaults. Unknown fields are ignored; unknown modules
/// are ignored and reported; an unknown `ev` or a value this build cannot honour is refused (fail closed).
pub fn parse(payload: &[u8]) -> std::result::Result<Entitlements, LicenseError> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(LicenseError::Format);
    }
    let v: Value = serde_json::from_slice(payload).map_err(|_| LicenseError::Format)?;
    let raw = match v.get("ent") {
        None | Some(Value::Null) => return Ok(Entitlements::legacy()),
        Some(e) => e,
    };
    let o = raw.as_object().ok_or_else(|| invalid("`ent` must be an object"))?;
    let ev = o
        .get("ev")
        .ok_or_else(|| invalid("`ev` is missing"))?
        .as_u64()
        .ok_or_else(|| invalid("`ev` must be a whole number"))?;
    if ev != 1 {
        return Err(unsupported(format!(
            "entitlement version {ev} is not supported by this version of TREZQORA; update the application"
        )));
    }
    let mode = text(o, "mode")?;
    let currency = text(o, "currency")?;
    let tax_mode = text(o, "tax_mode")?;
    let timezone = text(o, "timezone")?;
    if !KNOWN_MODES.contains(&mode) {
        return Err(invalid(format!("mode `{mode}` is not defined (PK or INTL)")));
    }
    if !KNOWN_CURRENCIES.contains(&currency) {
        return Err(invalid(format!("currency `{currency}` is not defined")));
    }
    if !KNOWN_TAX_MODES.contains(&tax_mode) {
        return Err(invalid(format!("tax_mode `{tax_mode}` is not defined (INCLUSIVE or EXCLUSIVE)")));
    }
    if !CONTRACT_TIMEZONES.contains(&timezone) {
        return Err(invalid(format!(
            "timezone `{timezone}` is not allowed; use one of {}",
            CONTRACT_TIMEZONES.join(", ")
        )));
    }
    // Defined by the contract but not honoured by this build yet: refused, never silently ignored.
    if mode != "PK" {
        return Err(unsupported(format!("mode `{mode}` is not available in this version")));
    }
    if currency != "PKR" {
        return Err(unsupported(format!("currency `{currency}` is not available in this version")));
    }
    if tax_mode != "INCLUSIVE" {
        return Err(unsupported(format!("tax_mode `{tax_mode}` is not available in this version")));
    }
    let max_branches = o
        .get("max_branches")
        .ok_or_else(|| invalid("`max_branches` is missing"))?
        .as_i64()
        .ok_or_else(|| invalid("`max_branches` must be a whole number"))?;
    if !(1..=1000).contains(&max_branches) {
        return Err(invalid("`max_branches` must be between 1 and 1000"));
    }
    let list = o
        .get("modules")
        .ok_or_else(|| invalid("`modules` is missing"))?
        .as_array()
        .ok_or_else(|| invalid("`modules` must be a list"))?;
    let mut modules = BTreeSet::new();
    let mut unknown = Vec::new();
    for m in list {
        let name = m.as_str().ok_or_else(|| invalid("every module name must be text"))?;
        match Module::parse(name) {
            Some(m) => {
                modules.insert(m);
            }
            None => {
                if !unknown.iter().any(|u| u == name) {
                    unknown.push(name.to_string());
                }
            }
        }
    }
    let mut features = BTreeMap::new();
    match o.get("features") {
        None | Some(Value::Null) => {}
        Some(Value::Object(f)) => {
            for (k, val) in f {
                features.insert(
                    k.clone(),
                    val.as_bool()
                        .ok_or_else(|| invalid(format!("feature `{k}` must be true or false")))?,
                );
            }
        }
        Some(_) => return Err(invalid("`features` must be an object")),
    }
    Ok(Entitlements {
        ev: 1,
        explicit: true,
        mode: mode.into(),
        currency: currency.into(),
        tax_mode: tax_mode.into(),
        timezone: timezone.into(),
        max_branches,
        modules,
        unknown_modules: unknown,
        features,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Installation state: replay protection and the locked profile.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntState {
    pub highest_issued_at: String,
    pub highest_license_id: String,
    pub profile: String,
    pub applied_at: String,
}

pub fn load_state(conn: &Connection) -> Result<Option<EntState>> {
    Ok(conn
        .query_row(
            "SELECT highest_issued_at, highest_license_id, profile, applied_at FROM entitlement_state WHERE id = 1",
            [],
            |r| {
                Ok(EntState {
                    highest_issued_at: r.get(0)?,
                    highest_license_id: r.get(1)?,
                    profile: r.get(2)?,
                    applied_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn later(a: Option<&str>, b: Option<&str>) -> Option<String> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x >= y { x } else { y }.to_string()),
        (Some(x), None) | (None, Some(x)) => Some(x.to_string()),
        (None, None) => None,
    }
}

/// Is `info` allowed on this installation? Refuses (1) a key issued before the newest key already applied here
/// (database value or external anchor, whichever is later) and (2) a key whose profile differs from the profile
/// fixed for this installation. The same `issued_at` is accepted, so re-entering the current key is harmless.
pub fn check_apply(conn: &Connection, anchor_highest: Option<&str>, info: &LicenseInfo) -> Result<()> {
    let state = load_state(conn)?;
    let highest = later(state.as_ref().map(|s| s.highest_issued_at.as_str()), anchor_highest);
    if let Some(h) = highest {
        if info.payload.issued_at.as_str() < h.as_str() {
            return Err(CoreError::License(LicenseError::Replayed));
        }
    }
    let locked = state.map_or_else(|| LEGACY_PROFILE.to_string(), |s| s.profile);
    if info.ent.profile() != locked {
        return Err(CoreError::License(LicenseError::EntitlementMismatch(format!(
            "this installation is fixed to {locked} but the key is for {}",
            info.ent.profile()
        ))));
    }
    Ok(())
}

/// Fresh install / pairing: only the external anchor can remember an earlier installation of this PC.
pub fn check_fresh(anchor_highest: Option<&str>, info: &LicenseInfo) -> Result<()> {
    match anchor_highest {
        Some(h) if info.payload.issued_at.as_str() < h => Err(CoreError::License(LicenseError::Replayed)),
        _ => Ok(()),
    }
}

/// The shop's profile as carried in a pairing grant; a grant from an older build has none and means the legacy profile.
pub fn grant_profile(profile: &str) -> &str {
    if profile.is_empty() {
        LEGACY_PROFILE
    } else {
        profile
    }
}

/// Records the applied licence (upsert) and writes the audit row. Call inside the caller's transaction.
/// `event` is `SETUP`, `JOIN`, `RENEWAL`, `REHOST` or `BOOT`. Never lowers `highest_issued_at`.
pub fn record_apply(conn: &Connection, env: &Env, info: &LicenseInfo, event: &str, now: &str) -> Result<()> {
    let old = load_state(conn)?;
    let (hi_at, hi_id) = match &old {
        Some(s) if s.highest_issued_at.as_str() > info.payload.issued_at.as_str() => {
            (s.highest_issued_at.clone(), s.highest_license_id.clone())
        }
        _ => (info.payload.issued_at.clone(), info.payload.license_id.clone()),
    };
    let profile = old.as_ref().map_or_else(|| info.ent.profile(), |s| s.profile.clone());
    conn.execute(
        "INSERT INTO entitlement_state(id, highest_issued_at, highest_license_id, profile, ent_json, applied_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET highest_issued_at = excluded.highest_issued_at, highest_license_id = excluded.highest_license_id,
            profile = excluded.profile, ent_json = excluded.ent_json, applied_at = excluded.applied_at",
        params![hi_at, hi_id, profile, ent_json(&info.ent), now],
    )?;
    if event != "BOOT" {
        let mut detail = format!(
            "{event} profile {} modules {}",
            info.ent.profile(),
            if info.ent.modules.is_empty() {
                "none".to_string()
            } else {
                info.ent.module_names().join(",")
            }
        );
        if !info.ent.unknown_modules.is_empty() {
            detail.push_str(&format!(" ignored unknown modules {}", info.ent.unknown_modules.join(",")));
        }
        audit::log(
            conn,
            env,
            "LICENSE_ENTITLEMENT_APPLIED",
            None,
            &info.payload.license_id,
            &detail,
            now,
        )?;
    }
    Ok(())
}

/// Informational copy only (never read back for decisions: modules always come from the verified payload).
fn ent_json(e: &Entitlements) -> String {
    serde_json::json!({
        "explicit": e.explicit, "mode": e.mode, "currency": e.currency, "tax_mode": e.tax_mode, "timezone": e.timezone,
        "max_branches": e.max_branches, "modules": e.module_names(), "unknown_modules": e.unknown_modules
    })
    .to_string()
}
