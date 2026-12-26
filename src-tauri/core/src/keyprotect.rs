//! EA-01 (Owner-approved plan `docs/EA01_DPAPI_PLAN.md`): a second lock on the hardware-sealed database key.
//! The Windows build passes a DPAPI protector for the current Windows user (implemented in the app crate, so this
//! crate keeps `#![forbid(unsafe_code)]`); other builds pass `NoProtector` and the keyring stays hardware-only.
use crate::Result;

pub trait KeyProtector {
    /// The protection's name, or `None` when this build has no protection (the keyring then stays `v: 1`).
    fn scheme(&self) -> Option<&'static str>;
    /// Locks `data`; `entropy` must be given again to unlock it.
    fn protect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>>;
    /// Unlocks data locked by `protect` for the same Windows user; any failure is an error, never other data.
    fn unprotect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>>;
}

/// No second lock (non-Windows builds and the older entry points). The keyring stays hardware-only (`v: 1`).
pub struct NoProtector;

impl KeyProtector for NoProtector {
    fn scheme(&self) -> Option<&'static str> {
        None
    }
    fn protect(&self, _data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>> {
        Err(crate::CoreError::Crypto("no key protection in this build".into()))
    }
    fn unprotect(&self, _data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>> {
        Err(crate::CoreError::Crypto("no key protection in this build".into()))
    }
}
