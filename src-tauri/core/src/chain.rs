//! Keyed tamper-evident hash chain (Blueprint 1.4).
//! Chains are per (counter, table). `row_hash = HMAC-SHA256(chain_key, prev 0x1F table 0x1F counter_id 0x1F seq 0x1F fields...)`.
use crate::crypto::hkdf32;
use crate::util::hex_encode;
use crate::{CoreError, Result};
use hmac::{Hmac, Mac};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const US: u8 = 0x1F;
const RS: u8 = 0x1E;

/// HKDF-derived chain key. Cleared from memory on drop.
pub struct ChainKey(Zeroizing<[u8; 32]>);

impl ChainKey {
    pub fn derive(chain_master_secret: &[u8; 32]) -> Self {
        ChainKey(Zeroizing::new(hkdf32(chain_master_secret, None, b"TREZQORA_CHAIN_V1")))
    }
    fn mac(&self) -> Result<Hmac<Sha256>> {
        Hmac::<Sha256>::new_from_slice(self.0.as_slice()).map_err(|_| CoreError::Crypto("bad chain key".into()))
    }
    /// Keyed HMAC used for the compact receipt QR signature (Blueprint 1.8).
    pub fn hmac_hex(&self, data: &[u8]) -> Result<String> {
        let mut m = self.mac()?;
        m.update(data);
        Ok(hex_encode(&m.finalize().into_bytes()))
    }
}

/// A hashed field value. Integers hash as decimal, text as stored, NULL as the single byte 0x00.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldVal {
    Null,
    Int(i64),
    Text(String),
}

impl FieldVal {
    pub fn text(s: &str) -> Self {
        FieldVal::Text(s.to_string())
    }
    pub fn opt_int(v: Option<i64>) -> Self {
        v.map_or(FieldVal::Null, FieldVal::Int)
    }
    fn bytes(&self) -> Vec<u8> {
        match self {
            FieldVal::Null => vec![0x00],
            FieldVal::Int(i) => i.to_string().into_bytes(),
            FieldVal::Text(t) => t.as_bytes().to_vec(),
        }
    }
}

pub fn genesis_hash(key: &ChainKey, counter_code: &str, table: &str) -> Result<String> {
    key.hmac_hex(format!("GENESIS_TREZQORA_V1|{counter_code}|{table}").as_bytes())
}

pub fn row_hash(key: &ChainKey, prev_hash: &str, table: &str, counter_id: i64, chain_seq: i64, fields: &[FieldVal]) -> Result<String> {
    let mut m = key.mac()?;
    m.update(prev_hash.as_bytes());
    m.update(&[US]);
    m.update(table.as_bytes());
    m.update(&[US]);
    m.update(counter_id.to_string().as_bytes());
    m.update(&[US]);
    m.update(chain_seq.to_string().as_bytes());
    for f in fields {
        m.update(&[US]);
        m.update(&f.bytes());
    }
    Ok(hex_encode(&m.finalize().into_bytes()))
}

/// `hex(SHA-256(line_1 0x1E line_2 ...))`, each line = its fields joined by 0x1F.
pub fn items_digest_from_lines(lines: &[Vec<FieldVal>]) -> String {
    let mut h = Sha256::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            h.update([RS]);
        }
        for (j, f) in line.iter().enumerate() {
            if j > 0 {
                h.update([US]);
            }
            h.update(f.bytes());
        }
    }
    hex_encode(&h.finalize())
}

/// Line tables covered by a header's `items_digest`: (line table, foreign key column, columns excluded).
pub struct ItemsSpec {
    pub parts: &'static [(&'static str, &'static str, &'static [&'static str])],
}

pub struct ChainSpec {
    pub table: &'static str,
    /// Hashed columns in order (Blueprint 1.4 table).
    pub fields: &'static [&'static str],
    pub items: Option<ItemsSpec>,
}

pub fn specs() -> Vec<ChainSpec> {
    vec![
        ChainSpec {
            table: "sales_invoices",
            fields: &[
                "invoice_number",
                "shift_id",
                "cashier_id",
                "customer_id",
                "payment_mode",
                "subtotal_paisa",
                "discount_total_paisa",
                "tax_total_paisa",
                "rounding_diff_paisa",
                "grand_total_paisa",
                "offline_qr_payload",
                "items_digest",
                "created_at",
            ],
            items: Some(ItemsSpec {
                parts: &[
                    ("sales_items", "invoice_id", &["returned_ea"]),
                    ("invoice_payments", "invoice_id", &[]),
                ],
            }),
        },
        ChainSpec {
            table: "grns",
            fields: &[
                "grn_number",
                "po_id",
                "supplier_id",
                "supplier_invoice_no",
                "total_cost_paisa",
                "received_by",
                "items_digest",
                "created_at",
            ],
            items: Some(ItemsSpec {
                parts: &[("grn_items", "grn_id", &[])],
            }),
        },
        ChainSpec {
            table: "customer_returns",
            fields: &[
                "return_number",
                "original_invoice_id",
                "shift_id",
                "refund_mode",
                "refund_amount_paisa",
                "processed_by",
                "approved_by",
                "items_digest",
                "created_at",
            ],
            items: Some(ItemsSpec {
                parts: &[("customer_return_items", "return_id", &[])],
            }),
        },
        ChainSpec {
            table: "supplier_returns",
            fields: &[
                "gate_pass_number",
                "grn_id",
                "supplier_id",
                "total_paid_cost_paisa",
                "created_by",
                "items_digest",
                "created_at",
            ],
            items: Some(ItemsSpec {
                parts: &[("supplier_return_items", "return_id", &[])],
            }),
        },
        ChainSpec {
            table: "supplier_claim_settlements",
            fields: &[
                "return_id",
                "settlement_type",
                "credit_amount_paisa",
                "replacement_grn_id",
                "settled_by",
                "notes",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "ledger_vouchers",
            fields: &[
                "voucher_number",
                "shift_id",
                "voucher_type",
                "party_id",
                "expense_category",
                "payment_channel",
                "amount_paisa",
                "notes",
                "created_by",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "shifts",
            fields: &[
                "id",
                "cashier_id",
                "opened_at",
                "closed_at",
                "opening_float_paisa",
                "cash_denominations_json",
                "declared_cash_paisa",
                "declared_credit_paisa",
                "declared_expenses_paisa",
                "declared_card_paisa",
                "declared_bank_online_paisa",
                "expected_cash_paisa",
                "expected_credit_paisa",
                "expected_card_paisa",
                "expected_bank_online_paisa",
            ],
            items: None,
        },
        ChainSpec {
            table: "stock_writeoffs",
            fields: &[
                "writeoff_number",
                "batch_id",
                "medicine_id",
                "qty_ea",
                "cost_value_paisa",
                "reason",
                "approved_by_owner_id",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "stock_movements",
            fields: &[
                "batch_id",
                "medicine_id",
                "movement_type",
                "qty_ea",
                "ref_type",
                "ref_number",
                "user_id",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "party_ledger_entries",
            fields: &[
                "party_type",
                "party_id",
                "ref_type",
                "ref_number",
                "debit_paisa",
                "credit_paisa",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "narcotics_register",
            fields: &[
                "entry_type",
                "medicine_id",
                "batch_id",
                "qty_in_ea",
                "qty_out_ea",
                "ref_number",
                "patient_name",
                "patient_id_phone",
                "doctor_name",
                "prescription_ref",
                "created_by",
                "created_at",
            ],
            items: None,
        },
        ChainSpec {
            table: "audit_log",
            fields: &["event_type", "user_id", "reference_code", "details", "created_at"],
            items: None,
        },
    ]
}

pub fn spec_for(table: &str) -> Result<ChainSpec> {
    specs()
        .into_iter()
        .find(|s| s.table == table)
        .ok_or_else(|| CoreError::Invalid(format!("not a chained table: {table}")))
}

pub struct Link {
    pub chain_seq: i64,
    pub prev_hash: String,
}

/// Next (chain_seq, prev_hash) for this counter's chain. Call inside the posting transaction.
pub fn next_link(conn: &Connection, key: &ChainKey, table: &str, counter_id: i64, counter_code: &str) -> Result<Link> {
    spec_for(table)?;
    let last: Option<(i64, String)> = {
        let mut st = conn.prepare(&format!(
            "SELECT chain_seq, row_hash FROM {table} WHERE counter_id = ?1 AND chain_seq IS NOT NULL ORDER BY chain_seq DESC LIMIT 1"
        ))?;
        let mut rows = st.query(params![counter_id])?;
        match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?)),
            None => None,
        }
    };
    Ok(match last {
        Some((seq, hash)) => Link {
            chain_seq: seq + 1,
            prev_hash: hash,
        },
        None => Link {
            chain_seq: 1,
            prev_hash: genesis_hash(key, counter_code, table)?,
        },
    })
}

fn field_from_ref(v: ValueRef<'_>) -> Result<FieldVal> {
    Ok(match v {
        ValueRef::Null => FieldVal::Null,
        ValueRef::Integer(i) => FieldVal::Int(i),
        ValueRef::Text(t) => FieldVal::Text(String::from_utf8_lossy(t).into_owned()),
        _ => return Err(CoreError::Invalid("unsupported value type in hashed column".into())),
    })
}

/// Recomputes `items_digest` for a header row from the line tables.
pub fn items_digest_for(conn: &Connection, items: &ItemsSpec, header_id: i64) -> Result<String> {
    let mut lines: Vec<Vec<FieldVal>> = Vec::new();
    for (table, fk, skip) in items.parts {
        let mut st = conn.prepare(&format!("SELECT * FROM {table} WHERE {fk} = ?1 ORDER BY id"))?;
        let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let mut rows = st.query(params![header_id])?;
        while let Some(r) = rows.next()? {
            let mut line = Vec::new();
            for (i, n) in names.iter().enumerate() {
                if skip.contains(&n.as_str()) {
                    continue;
                }
                line.push(field_from_ref(r.get_ref(i)?)?);
            }
            lines.push(line);
        }
    }
    Ok(items_digest_from_lines(&lines))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainIssue {
    SeqGap {
        expected: i64,
        found: i64,
    },
    PrevHashMismatch {
        seq: i64,
    },
    RowHashMismatch {
        seq: i64,
    },
    ItemsDigestMismatch {
        seq: i64,
    },
    /// The chain ends before its recorded head (`chain_heads`) or before the latest `chain_anchors` row: rows
    /// were cut from the tail.
    Truncated {
        last_seq: i64,
        expected_seq: i64,
    },
    /// The row at the head/anchor position has a different hash than the one recorded outside the chain.
    AnchorMismatch {
        seq: i64,
    },
}

#[derive(Debug, Clone)]
pub struct ChainReport {
    pub table: String,
    pub counter_code: String,
    pub rows: i64,
    pub issues: Vec<ChainIssue>,
}

impl ChainReport {
    pub fn ok(&self) -> bool {
        self.issues.is_empty()
    }
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![name],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn field_from_json(v: Option<&serde_json::Value>) -> Result<FieldVal> {
    Ok(match v {
        None | Some(serde_json::Value::Null) => FieldVal::Null,
        Some(serde_json::Value::Number(n)) => FieldVal::Int(
            n.as_i64()
                .ok_or_else(|| CoreError::Invalid("non-integer number in a held row".into()))?,
        ),
        Some(serde_json::Value::String(t)) => FieldVal::Text(t.clone()),
        Some(serde_json::Value::Bool(b)) => FieldVal::Int(*b as i64),
        Some(_) => return Err(CoreError::Invalid("nested value in a held row".into())),
    })
}

/// Held (quarantined) sync rows of one table, as parsed JSON objects. Empty on a database without the table.
fn held_objects(conn: &Connection, table: &str) -> Result<Vec<serde_json::Map<String, serde_json::Value>>> {
    if !table_exists(conn, "lan_sync_quarantine")? {
        return Ok(Vec::new());
    }
    let mut st = conn.prepare("SELECT payload_json FROM lan_sync_quarantine WHERE entity_table = ?1 ORDER BY id")?;
    let rows = st.query_map(params![table], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for p in rows {
        if let Ok(serde_json::Value::Object(mut o)) = serde_json::from_str::<serde_json::Value>(&p?) {
            o.remove("_held");
            out.push(o);
        }
    }
    Ok(out)
}

/// `items_digest_for` plus the matching held line rows, so a header whose lines wait in quarantine still verifies.
fn items_digest_bridged(conn: &Connection, items: &ItemsSpec, header_id: i64) -> Result<String> {
    if !table_exists(conn, "lan_sync_quarantine")? {
        return items_digest_for(conn, items, header_id);
    }
    let mut lines: Vec<(i64, Vec<FieldVal>)> = Vec::new();
    for (table, fk, skip) in items.parts {
        let mut st = conn.prepare(&format!("SELECT * FROM {table} WHERE {fk} = ?1 ORDER BY id"))?;
        let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let mut seen = std::collections::BTreeSet::new();
        let mut part: Vec<(i64, Vec<FieldVal>)> = Vec::new();
        {
            let mut rows = st.query(params![header_id])?;
            while let Some(r) = rows.next()? {
                let mut line = Vec::new();
                let mut id = 0;
                for (i, n) in names.iter().enumerate() {
                    if n == "id" {
                        id = r.get(i)?;
                    }
                    if skip.contains(&n.as_str()) {
                        continue;
                    }
                    line.push(field_from_ref(r.get_ref(i)?)?);
                }
                seen.insert(id);
                part.push((id, line));
            }
        }
        for o in held_objects(conn, table)? {
            let id = o.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            if o.get(*fk).and_then(|v| v.as_i64()) != Some(header_id) || !seen.insert(id) {
                continue;
            }
            let mut line = Vec::new();
            for n in &names {
                if skip.contains(&n.as_str()) {
                    continue;
                }
                line.push(field_from_json(o.get(n.as_str()))?);
            }
            part.push((id, line));
        }
        part.sort_by_key(|p| p.0);
        lines.extend(part);
    }
    Ok(items_digest_from_lines(&lines.into_iter().map(|l| l.1).collect::<Vec<_>>()))
}

struct ChainRow {
    id: i64,
    seq: i64,
    prev: String,
    hash: String,
    fields: Vec<FieldVal>,
}

/// Verifies one (counter, table) chain: continuity, linkage, keyed hashes and items digests. Rows held in the LAN
/// sync quarantine are walked with the applied rows (audit fix HIGH), and the tail is checked against the head kept
/// in `chain_heads` and the latest `chain_anchors` row (audit fix 3f).
pub fn verify_chain(conn: &Connection, key: &ChainKey, counter_id: i64, counter_code: &str, table: &str) -> Result<ChainReport> {
    let spec = spec_for(table)?;
    let cols = spec.fields.join(", ");
    let sql = format!(
        "SELECT id, chain_seq, prev_hash, row_hash, {cols} FROM {table} WHERE counter_id = ?1 AND chain_seq IS NOT NULL ORDER BY chain_seq"
    );
    let mut chain_rows: Vec<ChainRow> = Vec::new();
    {
        let mut st = conn.prepare(&sql)?;
        let mut rows = st.query(params![counter_id])?;
        while let Some(r) = rows.next()? {
            let mut fields = Vec::with_capacity(spec.fields.len());
            for i in 0..spec.fields.len() {
                fields.push(field_from_ref(r.get_ref(4 + i)?)?);
            }
            chain_rows.push(ChainRow {
                id: r.get(0)?,
                seq: r.get(1)?,
                prev: r.get(2)?,
                hash: r.get(3)?,
                fields,
            });
        }
    }
    // Applied tail (before held rows are merged in), for the head check.
    let applied_tail: Option<(i64, String)> = chain_rows.last().map(|r| (r.seq, r.hash.clone()));
    let seqs: std::collections::BTreeSet<i64> = chain_rows.iter().map(|r| r.seq).collect();
    for o in held_objects(conn, table)? {
        let (Some(cid), Some(seq), Some(prev), Some(hash), Some(id)) = (
            o.get("counter_id").and_then(|v| v.as_i64()),
            o.get("chain_seq").and_then(|v| v.as_i64()),
            o.get("prev_hash").and_then(|v| v.as_str()),
            o.get("row_hash").and_then(|v| v.as_str()),
            o.get("id").and_then(|v| v.as_i64()),
        ) else {
            continue;
        };
        if cid != counter_id || seqs.contains(&seq) {
            continue;
        }
        let mut fields = Vec::with_capacity(spec.fields.len());
        for f in spec.fields {
            fields.push(field_from_json(o.get(*f))?);
        }
        chain_rows.push(ChainRow {
            id,
            seq,
            prev: prev.to_string(),
            hash: hash.to_string(),
            fields,
        });
    }
    chain_rows.sort_by_key(|r| r.seq);
    let mut report = ChainReport {
        table: table.to_string(),
        counter_code: counter_code.to_string(),
        rows: 0,
        issues: Vec::new(),
    };
    let mut expected_seq = 1i64;
    let mut prev = genesis_hash(key, counter_code, table)?;
    for r in &chain_rows {
        report.rows += 1;
        let seq = r.seq;
        if seq != expected_seq {
            report.issues.push(ChainIssue::SeqGap {
                expected: expected_seq,
                found: seq,
            });
        }
        if r.prev != prev {
            report.issues.push(ChainIssue::PrevHashMismatch { seq });
        }
        let computed = row_hash(key, &r.prev, table, counter_id, seq, &r.fields)?;
        if !crate::crypto::ct_eq(computed.as_bytes(), r.hash.as_bytes()) {
            report.issues.push(ChainIssue::RowHashMismatch { seq });
        }
        if let Some(items) = &spec.items {
            let idx = spec.fields.iter().position(|f| *f == "items_digest");
            if let Some(ix) = idx {
                let stored_digest = match &r.fields[ix] {
                    FieldVal::Text(t) => t.clone(),
                    _ => String::new(),
                };
                if items_digest_bridged(conn, items, r.id)? != stored_digest {
                    report.issues.push(ChainIssue::ItemsDigestMismatch { seq });
                }
            }
        }
        prev = r.hash.clone();
        expected_seq = seq + 1;
    }
    // Tail truncation: the head moves with every chained insert in the same transaction.
    if table_exists(conn, "chain_heads")? {
        let head: Option<(i64, String)> = conn
            .query_row(
                "SELECT chain_seq, row_hash FROM chain_heads WHERE counter_id = ?1 AND table_name = ?2",
                params![counter_id, table],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let last = applied_tail.as_ref().map_or(0, |t| t.0);
        match (&head, &applied_tail) {
            (Some((hs, _)), _) if last < *hs => report.issues.push(ChainIssue::Truncated {
                last_seq: last,
                expected_seq: *hs,
            }),
            (Some((hs, hh)), Some((ts, th))) if ts == hs && th != hh => report.issues.push(ChainIssue::AnchorMismatch { seq: *hs }),
            (None, Some((ts, _))) => report.issues.push(ChainIssue::Truncated {
                last_seq: *ts,
                expected_seq: 0,
            }),
            _ => {}
        }
    }
    // The latest shift-close/backup anchor must still be in the chain with the same hash.
    let anchor: Option<(i64, String)> = conn
        .query_row(
            "SELECT chain_seq, row_hash FROM chain_anchors WHERE counter_id = ?1 AND table_name = ?2 ORDER BY chain_seq DESC LIMIT 1",
            params![counter_id, table],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((aseq, ahash)) = anchor {
        match chain_rows.iter().find(|r| r.seq == aseq) {
            None => {
                let last = chain_rows.last().map_or(0, |r| r.seq);
                if last < aseq {
                    report.issues.push(ChainIssue::Truncated {
                        last_seq: last,
                        expected_seq: aseq,
                    });
                }
            }
            Some(r) if r.hash != ahash => report.issues.push(ChainIssue::AnchorMismatch { seq: aseq }),
            _ => {}
        }
    }
    Ok(report)
}

/// Verifies every chain of every counter.
pub fn verify_all(conn: &Connection, key: &ChainKey) -> Result<Vec<ChainReport>> {
    let counters: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, counter_code FROM counters ORDER BY id")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let mut out = Vec::new();
    for (cid, code) in counters {
        for s in specs() {
            out.push(verify_chain(conn, key, cid, &code, s.table)?);
        }
    }
    Ok(out)
}

pub fn is_healthy(reports: &[ChainReport]) -> bool {
    reports.iter().all(ChainReport::ok)
}
