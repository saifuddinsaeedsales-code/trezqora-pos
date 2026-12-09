//! VENDOR-ONLY signing helpers. Compiled for `trezqora-keygen` (feature `vendor`) and for unit tests;
//! never part of the client application build.
use crate::license::LicensePayload;
use crate::recovery::TokenPayload;
use crate::signed;
use crate::{CoreError, Result};
use ed25519_dalek::{Signer, SigningKey};

pub fn new_signing_key() -> SigningKey {
    // Seed from the OS RNG via our own helper so the key type does not depend on a rand_core version.
    SigningKey::from_bytes(&crate::crypto::random_bytes::<32>())
}

pub fn signing_key_from_hex(hex: &str) -> Result<SigningKey> {
    let bytes = crate::util::hex_decode(hex.trim())?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| CoreError::Invalid("private key must be 64 hex chars".into()))?;
    Ok(SigningKey::from_bytes(&arr))
}

pub fn sign_blob(sk: &SigningKey, payload: &[u8]) -> String {
    signed::encode(payload, &sk.sign(payload).to_bytes())
}

pub fn issue_license(sk: &SigningKey, p: &LicensePayload) -> Result<String> {
    Ok(sign_blob(sk, &serde_json::to_vec(p)?))
}

/// R2-A: issues a licence whose signed payload also carries an `ent` block (any JSON value, so tests can craft
/// invalid ones too). A dummy key only in tests; the real keygen is a separate, later approval.
pub fn issue_license_with_ent(sk: &SigningKey, p: &LicensePayload, ent: &serde_json::Value) -> Result<String> {
    let mut v = serde_json::to_value(p)?;
    v.as_object_mut()
        .ok_or_else(|| CoreError::Invalid("payload is not an object".into()))?
        .insert("ent".into(), ent.clone());
    Ok(sign_blob(sk, &serde_json::to_vec(&v)?))
}

pub fn issue_token(sk: &SigningKey, p: &TokenPayload) -> Result<String> {
    Ok(sign_blob(sk, &serde_json::to_vec(p)?))
}
