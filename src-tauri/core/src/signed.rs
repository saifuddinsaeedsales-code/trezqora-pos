//! Vendor-signed blobs: `base64url(payload) "." base64url(ed25519 signature)`.
//! Verification uses the exact payload bytes that were transmitted (never a re-serialization).
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlobError {
    Format,
    BadSignature,
}

pub fn encode(payload: &[u8], signature: &[u8]) -> String {
    format!("{}.{}", URL_SAFE_NO_PAD.encode(payload), URL_SAFE_NO_PAD.encode(signature))
}

pub fn open(pk: &VerifyingKey, blob: &str) -> Result<Vec<u8>, BlobError> {
    let (p, s) = blob.trim().split_once('.').ok_or(BlobError::Format)?;
    let payload = URL_SAFE_NO_PAD.decode(p).map_err(|_| BlobError::Format)?;
    let sig_bytes = URL_SAFE_NO_PAD.decode(s).map_err(|_| BlobError::Format)?;
    let arr: [u8; 64] = sig_bytes.try_into().map_err(|_| BlobError::Format)?;
    pk.verify(&payload, &Signature::from_bytes(&arr))
        .map_err(|_| BlobError::BadSignature)?;
    Ok(payload)
}
