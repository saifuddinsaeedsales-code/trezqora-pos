//! EA-18 (enterprise audit): MAC / signature values are compared in constant time (every byte is looked at whatever
//! the first difference), so the time a check takes does not tell how many leading characters were right. The time
//! itself cannot be measured reliably in a unit test; these tests fix the helper's result and that the anchor and
//! receipt-QR checks still refuse altered values. All data is synthetic.
use crate::anchor::{self, AnchorData};
use crate::chain::ChainKey;
use crate::crypto::ct_eq;
use crate::receipt;

#[test]
fn ct_eq_matches_plain_equality() {
    assert!(ct_eq(b"", b""));
    assert!(ct_eq(b"abcdef", b"abcdef"));
    assert!(!ct_eq(b"abcdef", b"abcdeg"), "last byte differs");
    assert!(!ct_eq(b"abcdef", b"xbcdef"), "first byte differs");
    assert!(!ct_eq(b"abc", b"abcd"), "different lengths");
}

#[test]
fn altered_anchor_and_receipt_qr_are_still_refused() {
    let dir = tempfile::tempdir().unwrap();
    let data = AnchorData {
        highest_tx_timestamp: "2026-12-12 10:00:00".into(),
        trial_started: None,
        counter: 1,
        highest_issued_at: None,
    };
    anchor::write(dir.path(), &data).unwrap();
    assert_eq!(anchor::read(dir.path()).unwrap(), Some(data));
    let p = anchor::path(dir.path());
    let raw = std::fs::read_to_string(&p).unwrap();
    let last_hex = raw.rfind(|c: char| c.is_ascii_hexdigit()).unwrap();
    let flipped = if &raw[last_hex..=last_hex] == "0" { "1" } else { "0" };
    std::fs::write(&p, format!("{}{flipped}{}", &raw[..last_hex], &raw[last_hex + 1..])).unwrap();
    assert!(anchor::read(dir.path()).is_err(), "an anchor with one changed MAC digit is refused");

    let key = ChainKey::derive(&[9u8; 32]);
    let qr = receipt::qr_payload(&key, "INV-000001", "2026-12-12 10:00:00", 12_300).unwrap();
    assert_eq!(receipt::verify_qr(&key, &qr).unwrap(), "INV-000001");
    let mut bad = qr.clone();
    let c = if bad.ends_with('0') { '1' } else { '0' };
    bad.pop();
    bad.push(c);
    assert!(
        receipt::verify_qr(&key, &bad).is_err(),
        "a QR with one changed MAC digit is refused"
    );
}
