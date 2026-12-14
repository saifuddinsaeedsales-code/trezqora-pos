//! Thermal receipt (Blueprint 1.8, 4 TS01): compact signed QR reference, receipt body as Latin text, and ESC/POS
//! bytes (hand-written: init, bold, align, native QR `GS ( k`, cut). The QR is
//! `TZQ1|invoice_number|utc_time|grand_total_paisa|first 16 hex of HMAC(chain_key, those fields)`, at most 120 bytes.
use crate::chain::ChainKey;
use crate::dose;
use crate::expiry::tz_offset_secs;
use crate::money::format_paisa;
use crate::util::{fmt_ts, parse_ts};
use crate::{CoreError, Result};
use chrono::Duration;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub const QR_MAX_BYTES: usize = 120;

fn qr_body(invoice_number: &str, utc_time: &str, grand_total_paisa: i64) -> String {
    format!("TZQ1|{invoice_number}|{utc_time}|{grand_total_paisa}")
}

pub fn qr_payload(key: &ChainKey, invoice_number: &str, utc_time: &str, grand_total_paisa: i64) -> Result<String> {
    let body = qr_body(invoice_number, utc_time, grand_total_paisa);
    let mac = key.hmac_hex(body.as_bytes())?;
    let s = format!("{body}|{}", &mac[..16]);
    if s.len() > QR_MAX_BYTES {
        return Err(CoreError::Invalid("receipt QR payload is too long".into()));
    }
    Ok(s)
}

/// Checks a scanned receipt QR and returns the invoice number it names (RET-INV lookup by QR).
pub fn verify_qr(key: &ChainKey, scanned: &str) -> Result<String> {
    let parts: Vec<&str> = scanned.trim().split('|').collect();
    let bad = || CoreError::Invalid("this QR is not a TREZQORA receipt".into());
    if parts.len() != 5 || parts[0] != "TZQ1" {
        return Err(bad());
    }
    let total: i64 = parts[3].parse().map_err(|_| bad())?;
    let expect = qr_payload(key, parts[1], parts[2], total)?;
    if !crate::crypto::ct_eq(expect.as_bytes(), scanned.trim().as_bytes()) {
        return Err(CoreError::Invalid(
            "receipt QR signature does not match (altered or from another shop)".into(),
        ));
    }
    Ok(parts[1].to_string())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub text: String,
    pub bold: bool,
    pub center: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub invoice_number: String,
    pub width_chars: usize,
    pub lines: Vec<Line>,
    pub qr: String,
}

fn ascii(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' })
        .collect()
}

fn lr(left: &str, right: &str, w: usize) -> String {
    let l = ascii(left);
    let r = ascii(right);
    let room = w.saturating_sub(r.len() + 1);
    let l: String = l.chars().take(room).collect();
    format!("{l}{}{r}", " ".repeat(w - l.len() - r.len()))
}

fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in ascii(s).split_whitespace() {
        let mut word = word.to_string();
        while word.len() > w {
            let rest = word.split_off(w);
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(word);
            word = rest;
        }
        if cur.is_empty() {
            cur = word;
        } else if cur.len() + 1 + word.len() <= w {
            cur.push(' ');
            cur.push_str(&word);
        } else {
            out.push(std::mem::replace(&mut cur, word));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Builds the receipt for a posted invoice from the database (also used for reprints).
pub fn build(conn: &Connection, invoice_id: i64, reprint: bool) -> Result<Receipt> {
    let (name, addr, phone, drap, ntn, header, footer, width_mm, lang, tz): (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
    ) = conn.query_row(
        "SELECT pharmacy_name, pharmacy_address, pharmacy_phone, drap_license_no, ntn_strn, receipt_header, receipt_footer, paper_width_mm,
                receipt_language, timezone FROM app_settings WHERE id = 1",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        },
    )?;
    let w = if width_mm == 58 { 32 } else { 48 };
    let inv = conn
        .query_row(
            "SELECT i.invoice_number, i.created_at, u.full_name, c.name, i.subtotal_paisa, i.discount_total_paisa, i.tax_total_paisa,
                i.rounding_diff_paisa, i.grand_total_paisa, i.offline_qr_payload, i.fbr_status, i.fbr_invoice_no
             FROM sales_invoices i JOIN users u ON u.id = i.cashier_id LEFT JOIN customers c ON c.id = i.customer_id WHERE i.id = ?1",
            params![invoice_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    [r.get::<_, i64>(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?],
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("invoice not found".into()))?;
    let (number, created, cashier, customer, [subtotal, discount, tax, rounding, grand], qr, fbr_status, _fbr_no) = inv;
    let local = fmt_ts(parse_ts(&created)? + Duration::seconds(tz_offset_secs(&tz)?));
    let mut lines = Vec::new();
    let mut push = |text: String, bold: bool, center: bool| lines.push(Line { text, bold, center });
    for l in wrap(&name, w) {
        push(l, true, true);
    }
    for t in [addr, phone].iter().filter(|s| !s.is_empty()) {
        for l in wrap(t, w) {
            push(l, false, true);
        }
    }
    for (label, value) in [("DRAP Lic", &drap), ("NTN/STRN", &ntn)] {
        if !value.is_empty() {
            for l in wrap(&format!("{label}: {value}"), w) {
                push(l, false, true);
            }
        }
    }
    for l in wrap(&header, w) {
        push(l, false, true);
    }
    if reprint {
        push("*** REPRINT ***".into(), true, true);
    }
    push("-".repeat(w), false, false);
    push(lr(&format!("Invoice {number}"), &local[..16], w), true, false);
    push(format!("Cashier: {}", ascii(&cashier)), false, false);
    if let Some(c) = customer {
        push(format!("Customer: {}", ascii(&c)), false, false);
    }
    push("-".repeat(w), false, false);
    let mut st = conn.prepare(
        "SELECT m.brand_name, m.strength, m.storage_temp, m.dosage_form, m.ml_per_bottle, b.batch_number, b.expiry_date, s.is_foc, s.sold_ea,
            s.mrp_per_ea_paisa, s.discount_paisa, s.tax_paisa, s.line_total_paisa, s.dose_pattern, s.duration_code
         FROM sales_items s JOIN medicines m ON m.id = s.medicine_id JOIN stock_batches b ON b.id = s.batch_id
         WHERE s.invoice_id = ?1 ORDER BY s.id",
    )?;
    let mut rows = st.query(params![invoice_id])?;
    let mut last_schedule = String::new();
    while let Some(r) = rows.next()? {
        let brand: String = r.get(0)?;
        let strength: String = r.get(1)?;
        let temp: String = r.get(2)?;
        let form: String = r.get(3)?;
        let ml: i64 = r.get(4)?;
        let batch: String = r.get(5)?;
        let expiry: String = r.get(6)?;
        let qty: i64 = r.get(8)?;
        let mrp: i64 = r.get(9)?;
        let disc: i64 = r.get(10)?;
        let tax: i64 = r.get(11)?;
        let total: i64 = r.get(12)?;
        let pattern: String = r.get(13)?;
        let duration: String = r.get(14)?;
        push(ascii(&format!("{brand} {strength}")).chars().take(w).collect(), false, false);
        push(
            lr(&format!("  {qty} x {}", format_paisa(mrp)), &format_paisa(total), w),
            false,
            false,
        );
        let mut meta = format!("  B:{} Exp:{}", ascii(&batch), &expiry[..7]);
        if temp != "ROOM_15_25C" {
            meta.push_str(&format!(" {}", temp.replace('_', " ")));
        }
        push(meta.chars().take(w).collect(), false, false);
        if disc > 0 {
            push(lr("  Discount", &format!("-{}", format_paisa(disc)), w), false, false);
        }
        if tax > 0 {
            push(lr("  Tax", &format_paisa(tax), w), false, false);
        }
        if !pattern.is_empty() {
            if let Ok(d) = dose::calculate(&pattern, &duration, &form, ml) {
                let sched = if lang == "EN" { d.schedule_en } else { d.schedule_roman_ur };
                // A batch split repeats the same schedule; print it once per medicine.
                if sched != last_schedule {
                    for l in wrap(&format!("  Dose: {sched}"), w) {
                        push(l, false, false);
                    }
                    last_schedule = sched;
                }
            }
        }
    }
    push("-".repeat(w), false, false);
    push(lr("Subtotal", &format_paisa(subtotal), w), false, false);
    if discount > 0 {
        push(lr("Discount", &format!("-{}", format_paisa(discount)), w), false, false);
    }
    if tax > 0 {
        push(lr("Tax", &format_paisa(tax), w), false, false);
    }
    if rounding != 0 {
        push(lr("Rounding", &format_paisa(rounding), w), false, false);
    }
    push(lr("TOTAL PKR", &format_paisa(grand), w), true, false);
    let mut pst = conn.prepare("SELECT channel, amount_paisa FROM invoice_payments WHERE invoice_id = ?1 ORDER BY id")?;
    let pays = pst.query_map(params![invoice_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for p in pays {
        let (ch, amt) = p?;
        push(lr(&format!("  {}", ch.replace('_', " ")), &format_paisa(amt), w), false, false);
    }
    // No live FBR submission (Owner decision 2026-12-07): receipts never print an FBR number, QR or "verified".
    if fbr_status == "PENDING" {
        push("FBR PENDING".into(), true, true);
    }
    for l in wrap(&footer, w) {
        push(l, false, true);
    }
    Ok(Receipt {
        invoice_number: number,
        width_chars: w,
        lines,
        qr,
    })
}

// ------------------------------------------------------------------ ESC/POS

const ESC: u8 = 0x1b;
const GS: u8 = 0x1d;

fn qr_bytes(out: &mut Vec<u8>, data: &str) {
    let d = data.as_bytes();
    let len = d.len() + 3;
    out.extend_from_slice(&[GS, b'(', b'k', 4, 0, 49, 65, 50, 0]); // model 2
    out.extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 67, 6]); // module size 6
    out.extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 69, 49]); // error correction M
    out.extend_from_slice(&[GS, b'(', b'k', (len % 256) as u8, (len / 256) as u8, 49, 80, 48]);
    out.extend_from_slice(d);
    out.extend_from_slice(&[GS, b'(', b'k', 3, 0, 49, 81, 48]); // print
}

/// Printer test page (R1): paper-width ruler, connection and time. Pharmacy name only, no vendor name, no QR, no number.
pub fn test_page(pharmacy: &str, cols: usize, connection: &str, now: &str) -> Vec<u8> {
    let mut out = vec![ESC, b'@', ESC, b't', 0];
    let mut line = |center: bool, bold: bool, text: &str| {
        out.extend_from_slice(&[ESC, b'a', u8::from(center), ESC, b'E', u8::from(bold)]);
        let t: String = ascii(text).chars().take(cols).collect();
        out.extend_from_slice(t.as_bytes());
        out.push(b'\n');
    };
    line(true, true, pharmacy);
    line(true, false, "PRINTER TEST");
    line(false, false, &"=".repeat(cols));
    let ruler: String = (1..=cols).map(|i| char::from_digit((i % 10) as u32, 10).unwrap_or('0')).collect();
    line(false, false, &ruler);
    line(false, false, &format!("{cols} characters per line"));
    line(false, false, connection);
    line(false, false, now);
    line(false, false, &"=".repeat(cols));
    line(true, false, "If you can read this page,");
    line(true, false, "the printer is working.");
    out.extend_from_slice(b"\n\n\n\n");
    out.extend_from_slice(&[ESC, b'E', 0, ESC, b'a', 0, GS, b'V', 66, 0]);
    out
}

/// ESC/POS byte stream for a receipt (no driver; sent RAW through the spooler or a network port).
pub fn escpos(r: &Receipt) -> Vec<u8> {
    let mut out = vec![ESC, b'@', ESC, b't', 0]; // init, code page PC437 (Latin text only)
    for l in &r.lines {
        out.extend_from_slice(&[ESC, b'a', if l.center { 1 } else { 0 }]);
        out.extend_from_slice(&[ESC, b'E', u8::from(l.bold)]);
        out.extend(ascii(&l.text).bytes());
        out.push(b'\n');
    }
    out.extend_from_slice(&[ESC, b'E', 0, ESC, b'a', 1]);
    qr_bytes(&mut out, &r.qr);
    out.extend_from_slice(b"\n");
    out.extend(ascii(&r.invoice_number).bytes());
    out.extend_from_slice(b"\n\n\n\n");
    out.extend_from_slice(&[ESC, b'a', 0, GS, b'V', 66, 0]); // feed and partial cut
    out
}
