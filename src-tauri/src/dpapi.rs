//! EA-01 (Owner-approved plan `docs/EA01_DPAPI_PLAN.md`): the Windows lock on the database key. DPAPI for the
//! CURRENT Windows user (Owner answer 1), with no prompt (`CRYPTPROTECT_UI_FORBIDDEN`) and the keyring's own
//! entropy. The core crate stays free of `unsafe`; it only sees the `KeyProtector` trait.
use trezqora_core::keyprotect::KeyProtector;

/// The protector the running app passes to the core: DPAPI on Windows, none elsewhere (dev builds on Linux/macOS).
pub fn protector() -> &'static dyn KeyProtector {
    #[cfg(windows)]
    {
        &win::WindowsUser
    }
    #[cfg(not(windows))]
    {
        &trezqora_core::keyprotect::NoProtector
    }
}

#[cfg(windows)]
mod win {
    use trezqora_core::keyprotect::KeyProtector;
    use trezqora_core::{CoreError, Result};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

    /// DPAPI, current Windows user scope (no `CRYPTPROTECT_LOCAL_MACHINE`).
    pub struct WindowsUser;

    fn blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
        let len = u32::try_from(data.len()).map_err(|_| CoreError::Crypto("key data is too large".into()))?;
        Ok(CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: data.as_ptr() as *mut u8,
        })
    }

    /// Copies the buffer DPAPI allocated, wipes it and frees it with `LocalFree`.
    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if out.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: on success DPAPI returns `cbData` readable bytes at `pbData`, allocated with LocalAlloc; they are
        // copied, overwritten and freed exactly once here and never used again.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
            let copy = bytes.to_vec();
            bytes.iter_mut().for_each(|b| std::ptr::write_volatile(b, 0));
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
            copy
        }
    }

    impl KeyProtector for WindowsUser {
        fn scheme(&self) -> Option<&'static str> {
            Some("DPAPI current user")
        }

        fn protect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
            let input = blob(data)?;
            let extra = blob(entropy)?;
            let mut out = CRYPT_INTEGER_BLOB::default();
            // SAFETY: `input` and `extra` point into `data` and `entropy`, which outlive the call; DPAPI only reads
            // them. `out` receives a LocalAlloc buffer that `take` frees.
            unsafe {
                CryptProtectData(
                    &input,
                    PCWSTR::null(),
                    Some(&extra),
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            }
            .map_err(|e| CoreError::Crypto(format!("Windows could not lock the key: {}", e.code())))?;
            Ok(take(out))
        }

        fn unprotect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
            let input = blob(data)?;
            let extra = blob(entropy)?;
            let mut out = CRYPT_INTEGER_BLOB::default();
            // SAFETY: as in `protect`; no description is requested, so nothing else needs freeing.
            unsafe { CryptUnprotectData(&input, None, Some(&extra), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
                .map_err(|e| CoreError::Crypto(format!("Windows could not open the key: {}", e.code())))?;
            Ok(take(out))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Plan section 8 test 7 (runs on the Windows CI job): a real DPAPI round trip; wrong entropy and tampered
        /// data are refused.
        #[test]
        fn dpapi_round_trip_and_tamper_refused() {
            let p = WindowsUser;
            let data = b"synthetic wrap list, not a real key";
            let locked = p.protect(data, b"TREZQORA_KEY_V2salt").expect("DPAPI protect");
            assert_ne!(&locked[..], &data[..]);
            assert_eq!(p.unprotect(&locked, b"TREZQORA_KEY_V2salt").expect("DPAPI unprotect"), data);
            assert!(p.unprotect(&locked, b"TREZQORA_KEY_V2other").is_err(), "other entropy refused");
            let mut bad = locked.clone();
            let last = bad.len() - 1;
            bad[last] ^= 0x55;
            assert!(p.unprotect(&bad, b"TREZQORA_KEY_V2salt").is_err(), "tampered data refused");
        }
    }
}
