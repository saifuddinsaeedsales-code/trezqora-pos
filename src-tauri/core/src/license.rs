//! Ed25519 hardware-locked license (Blueprint 1.6). Only the vendor PUBLIC key is embedded here.
use crate::machine::MachineId;
use crate::signed::{self, BlobError};
use crate::util::diff_days;
use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Vendor Ed25519 public key (64 hex chars). It comes from the offline vendor console kept
/// outside this repo; the matching private key never enters this repo or any client build.
/// An all-zero key would mean "not configured" and refuse every licence.
pub const VENDOR_PUBLIC_KEY_HEX: &str = "fb39343fb602e9bae6be14e7181877ef88fd4f9144edff5ef833b35f5e5894f5";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    Format,
    BadSignature,
    WrongMachine,
    BadPlan,
    VendorKeyNotConfigured,
    TrialAlreadyUsed,
    /// R2-A: the signed `ent` block is malformed or breaks a contract rule.
    EntitlementInvalid(String),
    /// R2-A: the `ent` block is well formed but asks for something this build cannot honour yet.
    EntitlementUnsupported(String),
    /// R2-A: the licence profile (mode, currency, tax mode) differs from the one fixed for this installation or shop.
    EntitlementMismatch(String),
    /// R2-A: an older licence than the newest one already applied on this installation.
    Replayed,
}

impl fmt::Display for LicenseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LicenseError::Format => "license key is malformed",
            LicenseError::BadSignature => "license signature is invalid",
            LicenseError::WrongMachine => "license belongs to a different computer",
            LicenseError::BadPlan => "license plan or limits are invalid",
            LicenseError::VendorKeyNotConfigured => "vendor public key is not configured in this build",
            LicenseError::TrialAlreadyUsed => "the trial was already used on this computer",
            LicenseError::EntitlementInvalid(m) => return write!(f, "license entitlements are invalid: {m}"),
            LicenseError::EntitlementUnsupported(m) => return write!(f, "license asks for something this version cannot do: {m}"),
            LicenseError::EntitlementMismatch(m) => return write!(f, "license does not fit this installation: {m}"),
            LicenseError::Replayed => "this license key is older than the newest one already used on this installation",
        })
    }
}

impl From<BlobError> for LicenseError {
    fn from(e: BlobError) -> Self {
        match e {
            BlobError::Format => LicenseError::Format,
            BlobError::BadSignature => LicenseError::BadSignature,
        }
    }
}

pub fn parse_public_key(hex: &str) -> Result<VerifyingKey, LicenseError> {
    let bytes = crate::util::hex_decode(hex).map_err(|_| LicenseError::VendorKeyNotConfigured)?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| LicenseError::VendorKeyNotConfigured)?;
    if arr == [0u8; 32] {
        return Err(LicenseError::VendorKeyNotConfigured);
    }
    VerifyingKey::from_bytes(&arr).map_err(|_| LicenseError::VendorKeyNotConfigured)
}

/// The embedded vendor key. Debug builds may override it with `TREZQORA_DEV_PUBKEY_HEX` for development.
pub fn vendor_public_key() -> Result<VerifyingKey, LicenseError> {
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("TREZQORA_DEV_PUBKEY_HEX") {
        return parse_public_key(&v);
    }
    parse_public_key(VENDOR_PUBLIC_KEY_HEX)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct LicensePayload {
    pub v: u8,
    pub license_id: String,
    pub customer: String,
    pub machine_id: String,
    pub plan: String,
    pub max_counters: i64,
    pub issued_at: String,
    pub expiry_date: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseState {
    Valid,
    /// 0..=15 days before expiry: warn.
    ExpiringSoon,
    /// Up to 7 days after expiry: selling continues with a banner.
    Grace,
    /// Past grace: new postings blocked (read-only) until a renewal key is entered.
    Blocked,
}

#[derive(Debug, Clone)]
pub struct LicenseInfo {
    pub payload: LicensePayload,
    /// R2-A: entitlements from the signed payload (legacy defaults when the key has no `ent` block).
    pub ent: crate::entitlement::Entitlements,
    pub state: LicenseState,
    /// Days until expiry (negative after expiry).
    pub days_left: i64,
}

impl LicenseInfo {
    pub fn allows_posting(&self) -> bool {
        self.state != LicenseState::Blocked
    }
    pub fn is_trial(&self) -> bool {
        self.payload.plan == "TRIAL_7D"
    }
}

pub fn state_for(expiry_date: &str, today: &str) -> Result<(LicenseState, i64), LicenseError> {
    let days_left = diff_days(expiry_date, today).map_err(|_| LicenseError::Format)?;
    let st = if days_left > 15 {
        LicenseState::Valid
    } else if days_left >= 0 {
        LicenseState::ExpiringSoon
    } else if days_left >= -7 {
        LicenseState::Grace
    } else {
        LicenseState::Blocked
    };
    Ok((st, days_left))
}

/// Verifies signature, machine binding (2 of 3 parts), plan limits and expiry state.
pub fn verify_license(pk: &VerifyingKey, key: &str, local: &MachineId, today: &str) -> Result<LicenseInfo, LicenseError> {
    let bytes = signed::open(pk, key)?;
    let payload: LicensePayload = serde_json::from_slice(&bytes).map_err(|_| LicenseError::Format)?;
    if payload.v != 1 {
        return Err(LicenseError::Format);
    }
    let bound = MachineId::parse(&payload.machine_id).ok_or(LicenseError::Format)?;
    if !bound.matches(local) {
        return Err(LicenseError::WrongMachine);
    }
    match payload.plan.as_str() {
        "TRIAL_7D" => {
            let span = diff_days(&payload.expiry_date, &payload.issued_at).map_err(|_| LicenseError::Format)?;
            if payload.max_counters != 1 || !(0..=7).contains(&span) {
                return Err(LicenseError::BadPlan);
            }
        }
        "SINGLE" => {
            if payload.max_counters != 1 {
                return Err(LicenseError::BadPlan);
            }
        }
        "PRO" => {
            if payload.max_counters < 1 {
                return Err(LicenseError::BadPlan);
            }
        }
        _ => return Err(LicenseError::BadPlan),
    }
    let (state, days_left) = state_for(&payload.expiry_date, today)?;
    let ent = crate::entitlement::parse(&bytes)?;
    Ok(LicenseInfo {
        payload,
        ent,
        state,
        days_left,
    })
}
