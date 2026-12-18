//! TF01 Finance (Blueprint 4): `TF01-A02` Customer Credit recovery (`CRV`), `TF01-A03` Supplier payment (`SPV`), shift
//! `EXPENSE` vouchers, and party statements from `v_party_statement`. Every voucher is a chained, immutable
//! `ledger_vouchers` row; CRV/SPV also write the chained party ledger in the same transaction.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{approve_with_owner_pin, first_owner_id, AuthUser, Permissions};
use crate::chain::{next_link, row_hash, FieldVal};
use crate::ids::{next_doc_number, next_id};
use crate::ledger::{self, PartyEntry};
use crate::money;
use crate::perms;
use crate::shift;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const VOUCHER_CHANNELS: [&str; 3] = ["CASH", "BANK_ONLINE", "CHEQUE"];
pub const VOUCHER_KINDS: [&str; 3] = ["CRV", "SPV", "EXPENSE"];
/// Refusal when a CASH expense would take more than the open shift's expected cash. It never names an amount:
/// the cashier's closing is blind.
pub const DRAWER_REFUSAL: &str = "expense is more than the cash in the drawer";

pub fn tf_khata_recovery(p: &Permissions) -> bool {
    p.tf_khata_recovery
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoucherInput {
    /// `CRV`, `SPV` or `EXPENSE`.
    pub kind: String,
    /// Customer id (CRV) or supplier id (SPV); none for EXPENSE.
    #[serde(default)]
    pub party_id: Option<i64>,
    #[serde(default)]
    pub expense_category: String,
    pub payment_channel: String,
    pub amount_paisa: i64,
    #[serde(default)]
    pub notes: String,
    /// Owner PIN: needed when a non-Owner posts a CASH expense (M1); ignored otherwise.
    #[serde(default)]
    pub owner_pin: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Voucher {
    pub id: i64,
    pub voucher_number: String,
    pub voucher_type: String,
    pub party_id: Option<i64>,
    pub party_name: String,
    pub expense_category: String,
    pub payment_channel: String,
    pub amount_paisa: i64,
    pub notes: String,
    pub shift_id: Option<i64>,
    pub created_at: String,
}

fn clean_text(s: &str, max: usize, what: &str) -> Result<String> {
    let t = s.trim();
    if t.chars().count() > max {
        return Err(CoreError::Invalid(format!("{what} is longer than {max} characters")));
    }
    Ok(t.to_string())
}

/// Posts one CRV / SPV / EXPENSE voucher.
/// - CRV needs `tf_khata_recovery` (or Owner), a customer, and at most what the customer owes; ledger credit.
/// - SPV is Owner-only, needs a supplier, and at most what is payable; ledger debit.
/// - EXPENSE needs the poster's open shift and a category. A CASH expense may never make the shift's expected
///   cash negative (Owner included), and a non-Owner's CASH expense needs the Owner PIN (M1, Owner decision). The PIN
///   is checked first, in its own step like a customer return, so failed attempts survive and a cashier cannot use
///   the drawer refusal to learn the expected cash without the Owner present.
///
/// A CASH voucher always needs the poster's open shift (cash moves through a drawer); any voucher is tied to the
/// poster's open shift when there is one, so the blind closing nets it out.
pub fn post_voucher(ctx: &CoreContext, u: &AuthUser, input: &VoucherInput, now: &str) -> Result<Voucher> {
    ctx.ensure_module(crate::entitlement::Module::Finance)?;
    match input.kind.as_str() {
        "CRV" => perms::write(ctx, u, tf_khata_recovery, "tf_khata_recovery")?,
        "SPV" => perms::owner_write(ctx, u, "supplier payments")?,
        "EXPENSE" => {
            if !(u.is_owner() || u.permissions.pos_sale) {
                return Err(CoreError::Forbidden("needs the pos_sale permission".into()));
            }
            ctx.ensure_posting_allowed()?;
        }
        _ => return Err(CoreError::Invalid("voucher must be CRV, SPV or EXPENSE".into())),
    }
    if !VOUCHER_CHANNELS.contains(&input.payment_channel.as_str()) {
        return Err(CoreError::Invalid("payment channel must be CASH, BANK_ONLINE or CHEQUE".into()));
    }
    if !(1..=money::MAX_PAISA).contains(&input.amount_paisa) {
        return Err(CoreError::Invalid("amount must be above 0".into()));
    }
    let notes = clean_text(&input.notes, 300, "notes")?;
    let category = clean_text(&input.expense_category, 60, "expense category")?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    let cash_expense = input.kind == "EXPENSE" && input.payment_channel == "CASH";
    let approver = if cash_expense && !u.is_owner() {
        match shift::current(conn, env.counter_id, u.id)? {
            None => return Err(no_shift()),
            // Refused before the PIN step, so a bad clock costs no approval attempt.
            Some(s) => {
                crate::guard::check(conn, now)?; // the 24 h clock refusal keeps priority
                shift::ensure_not_before_open(&s, now)?
            }
        }
        if input.owner_pin.is_empty() {
            return Err(CoreError::Invalid("Owner PIN is required for a cash expense".into()));
        }
        let owner = first_owner_id(conn)?.ok_or_else(|| CoreError::Invalid("no active Owner".into()))?;
        // Fail fast before the PIN step; db::posting re-checks inside the transaction.
        crate::guard::check(conn, now)?;
        approve_with_owner_pin(
            conn,
            env,
            owner,
            &input.owner_pin,
            "CASH_EXPENSE",
            &format!("EXPENSE CASH {}", input.amount_paisa),
            now,
        )?;
        Some(owner)
    } else {
        None
    };
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let open = shift::current(conn, env.counter_id, u.id)?;
            if let Some(s) = &open {
                shift::ensure_not_before_open(s, now)?;
            }
            if open.is_none() && (input.payment_channel == "CASH" || input.kind == "EXPENSE") {
                return Err(no_shift());
            }
            let shift_id = open.map(|s| s.id);
            if let (true, Some(sid)) = (cash_expense, shift_id) {
                check_drawer(conn, sid, input.amount_paisa)?;
            }
            let (vtype, doc, party_id, party_name, category) = match input.kind.as_str() {
                "CRV" => {
                    let id = input
                        .party_id
                        .ok_or_else(|| CoreError::Invalid("Customer: choose the customer".into()))?;
                    let (name, bal): (String, i64) = conn
                        .query_row(
                            "SELECT name, current_balance_paisa FROM customers WHERE id = ?1",
                            params![id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?
                        .ok_or_else(|| CoreError::Invalid("Customer: not found".into()))?;
                    if input.amount_paisa > bal {
                        return Err(CoreError::Invalid(format!(
                            "amount is more than the customer owes ({})",
                            money::format_paisa(bal.max(0))
                        )));
                    }
                    ("CRV_CUSTOMER_RECEIPT", "CRV", Some(id), name, String::new())
                }
                "SPV" => {
                    let id = input
                        .party_id
                        .ok_or_else(|| CoreError::Invalid("Supplier: choose the supplier".into()))?;
                    let (name, code, bal): (String, String, i64) = conn
                        .query_row(
                            "SELECT name, supplier_code, current_balance_paisa FROM suppliers WHERE id = ?1",
                            params![id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?
                        .ok_or_else(|| CoreError::Invalid("Supplier: not found".into()))?;
                    if code == "SYS-OPENING" {
                        return Err(CoreError::Invalid("the opening-stock supplier cannot be paid".into()));
                    }
                    if input.amount_paisa > bal {
                        return Err(CoreError::Invalid(format!(
                            "amount is more than the payable balance ({})",
                            money::format_paisa(bal.max(0))
                        )));
                    }
                    ("SPV_SUPPLIER_PAYMENT", "SPV", Some(id), name, String::new())
                }
                _ => {
                    if input.party_id.is_some() {
                        return Err(CoreError::Invalid("an expense has no party".into()));
                    }
                    if category.is_empty() {
                        return Err(CoreError::Invalid("enter the expense category".into()));
                    }
                    ("EXPENSE", "EXP", None, String::new(), category.clone())
                }
            };
            let number = next_doc_number(conn, env.counter_id, &env.counter_code, doc)?;
            let table = "ledger_vouchers";
            let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
            let fields = [
                FieldVal::text(&number),
                FieldVal::opt_int(shift_id),
                FieldVal::text(vtype),
                FieldVal::opt_int(party_id),
                FieldVal::text(&category),
                FieldVal::text(&input.payment_channel),
                FieldVal::Int(input.amount_paisa),
                FieldVal::text(&notes),
                FieldVal::Int(u.id),
                FieldVal::text(now),
            ];
            let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
            let id = next_id(conn, table, env.counter_id)?;
            conn.execute(
                "INSERT INTO ledger_vouchers(id, voucher_number, counter_id, shift_id, voucher_type, party_id, expense_category,
                    payment_channel, amount_paisa, notes, created_by, chain_seq, prev_hash, row_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    id,
                    number,
                    env.counter_id,
                    shift_id,
                    vtype,
                    party_id,
                    category,
                    input.payment_channel,
                    input.amount_paisa,
                    notes,
                    u.id,
                    link.chain_seq,
                    link.prev_hash,
                    hash,
                    now
                ],
            )?;
            match (vtype, party_id) {
                ("CRV_CUSTOMER_RECEIPT", Some(pid)) => {
                    ledger::append(
                        conn,
                        env,
                        &PartyEntry {
                            party_type: "CUSTOMER",
                            party_id: pid,
                            ref_type: "CRV",
                            ref_number: &number,
                            debit_paisa: 0,
                            credit_paisa: input.amount_paisa,
                        },
                        now,
                    )?;
                }
                ("SPV_SUPPLIER_PAYMENT", Some(pid)) => {
                    // EA-11: match the payment to the oldest open GRNs before its own ledger row exists.
                    crate::ageing::allocate_spv(conn, env, id, pid, input.amount_paisa)?;
                    ledger::append(
                        conn,
                        env,
                        &PartyEntry {
                            party_type: "SUPPLIER",
                            party_id: pid,
                            ref_type: "SPV",
                            ref_number: &number,
                            debit_paisa: input.amount_paisa,
                            credit_paisa: 0,
                        },
                        now,
                    )?;
                }
                _ => {}
            }
            audit::log(
                conn,
                env,
                "VOUCHER_POSTED",
                Some(u.id),
                &number,
                &format!("{} {} {}", vtype, input.payment_channel, input.amount_paisa),
                now,
            )?;
            if let Some(owner) = approver {
                audit::log(
                    conn,
                    env,
                    "CASH_EXPENSE_APPROVED",
                    Some(u.id),
                    &number,
                    &format!("amount {} approved by {owner}", input.amount_paisa),
                    now,
                )?;
            }
            Ok(Voucher {
                id,
                voucher_number: number.clone(),
                voucher_type: vtype.to_string(),
                party_id,
                party_name,
                expense_category: category.clone(),
                payment_channel: input.payment_channel.clone(),
                amount_paisa: input.amount_paisa,
                notes: notes.clone(),
                shift_id,
                created_at: now.to_string(),
            })
        },
    )
}

fn no_shift() -> CoreError {
    CoreError::Invalid("open your shift first: cash vouchers and expenses belong to a shift".into())
}

/// M1 drawer cap: a CASH expense may take at most the open shift's expected cash (float + cash in - cash out).
fn check_drawer(conn: &Connection, shift_id: i64, amount: i64) -> Result<()> {
    let cash = shift::expected_for(conn, shift_id)?.cash_paisa;
    if cash.checked_sub(amount).is_none_or(|left| left < 0) {
        return Err(CoreError::Invalid(DRAWER_REFUSAL.into()));
    }
    Ok(())
}

/// Recent vouchers: the Owner sees all; others see only vouchers they posted.
pub fn list_vouchers(ctx: &CoreContext, u: &AuthUser, limit: i64) -> Result<Vec<Voucher>> {
    let mut st = ctx.conn.prepare(
        "SELECT v.id, v.voucher_number, v.voucher_type, v.party_id,
                COALESCE(CASE v.voucher_type WHEN 'CRV_CUSTOMER_RECEIPT' THEN c.name WHEN 'SPV_SUPPLIER_PAYMENT' THEN s.name END, ''),
                v.expense_category, v.payment_channel, v.amount_paisa, v.notes, v.shift_id, v.created_at
         FROM ledger_vouchers v
         LEFT JOIN customers c ON v.voucher_type = 'CRV_CUSTOMER_RECEIPT' AND c.id = v.party_id
         LEFT JOIN suppliers s ON v.voucher_type = 'SPV_SUPPLIER_PAYMENT' AND s.id = v.party_id
         WHERE ?1 = 1 OR v.created_by = ?2
         ORDER BY v.created_at DESC, v.id DESC LIMIT ?3",
    )?;
    let rows = st.query_map(params![i64::from(u.is_owner()), u.id, limit.clamp(1, 500)], |r| {
        Ok(Voucher {
            id: r.get(0)?,
            voucher_number: r.get(1)?,
            voucher_type: r.get(2)?,
            party_id: r.get(3)?,
            party_name: r.get(4)?,
            expense_category: r.get(5)?,
            payment_channel: r.get(6)?,
            amount_paisa: r.get(7)?,
            notes: r.get(8)?,
            shift_id: r.get(9)?,
            created_at: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatementRow {
    pub id: i64,
    pub ref_type: String,
    pub ref_number: String,
    pub debit_paisa: i64,
    pub credit_paisa: i64,
    pub running_balance_paisa: i64,
    pub created_at: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Statement {
    pub party_type: String,
    pub party_id: i64,
    pub party_name: String,
    pub rows: Vec<StatementRow>,
    /// Running balance after the last row (receivable + for customers, payable + for suppliers).
    pub closing_balance_paisa: i64,
    /// Balance cache on the party row; must equal the closing balance (Verifier cross-check).
    pub cached_balance_paisa: i64,
}

/// Party statement with running balances from `v_party_statement`. Customer statements need
/// `tf_khata_recovery` (or Owner); supplier statements are Owner-only (cost data).
pub fn party_statement(ctx: &CoreContext, u: &AuthUser, party_type: &str, party_id: i64) -> Result<Statement> {
    let (name, cached) = match party_type {
        "CUSTOMER" => {
            perms::has(u, tf_khata_recovery, "tf_khata_recovery")?;
            party(&ctx.conn, "customers", party_id)?
        }
        "SUPPLIER" => {
            perms::owner(u, "supplier statements")?;
            party(&ctx.conn, "suppliers", party_id)?
        }
        _ => return Err(CoreError::Invalid("party type must be CUSTOMER or SUPPLIER".into())),
    };
    // List in the view's own window order (created_at, counter_id, id) so each running balance follows the one above.
    let mut st = ctx.conn.prepare(
        "SELECT v.id, v.ref_type, v.ref_number, v.debit_paisa, v.credit_paisa, v.running_balance_paisa, v.created_at
         FROM v_party_statement v JOIN party_ledger_entries e ON e.id = v.id
         WHERE v.party_type = ?1 AND v.party_id = ?2 ORDER BY e.created_at, e.counter_id, e.id",
    )?;
    let rows = st.query_map(params![party_type, party_id], |r| {
        Ok(StatementRow {
            id: r.get(0)?,
            ref_type: r.get(1)?,
            ref_number: r.get(2)?,
            debit_paisa: r.get(3)?,
            credit_paisa: r.get(4)?,
            running_balance_paisa: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    let rows = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Statement {
        party_type: party_type.to_string(),
        party_id,
        party_name: name,
        closing_balance_paisa: rows.last().map_or(0, |r| r.running_balance_paisa),
        cached_balance_paisa: cached,
        rows,
    })
}

fn party(conn: &Connection, table: &str, id: i64) -> Result<(String, i64)> {
    conn.query_row(
        &format!("SELECT name, current_balance_paisa FROM {table} WHERE id = ?1"),
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| CoreError::Invalid("party not found".into()))
}
