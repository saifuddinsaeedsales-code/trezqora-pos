//! PIN login with per-user lockout (Blueprint 1.6). Owner PIN >= 6 digits, Cashier PIN 4-6 digits, argon2id.
//! 5 consecutive failures lock THAT user for 1, then 5, 15, 60 minutes (cap). Locking the Owner never blocks cashiers.
use crate::audit::{self, Env};
use crate::ids::next_id;
use crate::util::{add_secs, diff_secs};
use crate::{CoreError, Result};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_FAILURES: i64 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// Wrong username or PIN. `attempts_left` is None when the username is unknown (no enumeration hint).
    Invalid {
        attempts_left: Option<i64>,
    },
    Locked {
        until: String,
    },
    Inactive,
    PinPolicy(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::Invalid { attempts_left: Some(n) } => write!(f, "wrong username or PIN ({n} attempts left)"),
            AuthError::Invalid { attempts_left: None } => write!(f, "wrong username or PIN"),
            AuthError::Locked { until } => write!(f, "this user is locked until {until} UTC"),
            AuthError::Inactive => write!(f, "this user is disabled"),
            AuthError::PinPolicy(m) => write!(f, "{m}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Role {
    Owner,
    Cashier,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "OWNER",
            Role::Cashier => "CASHIER",
        }
    }
    fn parse(s: &str) -> Role {
        if s == "OWNER" {
            Role::Owner
        } else {
            Role::Cashier
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    #[serde(default)]
    pub pos_sale: bool,
    #[serde(default)]
    pub pos_return: bool,
    #[serde(default)]
    pub tm_grn: bool,
    #[serde(default)]
    pub tm_supplier_return: bool,
    #[serde(default)]
    pub tp_create_po: bool,
    #[serde(default)]
    pub ti_view_stock: bool,
    #[serde(default)]
    pub tf_khata_recovery: bool,
    #[serde(default)]
    pub tx_view_sales: bool,
}

impl Permissions {
    pub fn all() -> Self {
        Permissions {
            pos_sale: true,
            pos_return: true,
            tm_grn: true,
            tm_supplier_return: true,
            tp_create_po: true,
            ti_view_stock: true,
            tf_khata_recovery: true,
            tx_view_sales: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
    pub full_name: String,
    pub role: Role,
    pub permissions: Permissions,
}

impl AuthUser {
    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }
}

pub fn validate_pin(role: Role, pin: &str) -> std::result::Result<(), AuthError> {
    if !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AuthError::PinPolicy("PIN must contain digits only".into()));
    }
    let (min, max) = match role {
        Role::Owner => (6, 12),
        Role::Cashier => (4, 6),
    };
    if pin.len() < min || pin.len() > max {
        return Err(AuthError::PinPolicy(match role {
            Role::Owner => "Owner PIN must be 6 to 12 digits".into(),
            Role::Cashier => "Cashier PIN must be 4 to 6 digits".into(),
        }));
    }
    Ok(())
}

pub fn hash_pin(pin: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| CoreError::Crypto("PIN hashing failed".into()))
}

pub fn verify_pin(hash: &str, pin: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|p| Argon2::default().verify_password(pin.as_bytes(), &p).is_ok())
}

/// Lockout minutes for the n-th consecutive lock (1 -> 1, 2 -> 5, 3 -> 15, 4+ -> 60).
pub fn lock_minutes(level: i64) -> i64 {
    match level {
        ..=1 => 1,
        2 => 5,
        3 => 15,
        _ => 60,
    }
}

pub fn create_user(conn: &Connection, counter_no: i64, username: &str, full_name: &str, role: Role, pin: &str, now: &str) -> Result<i64> {
    validate_pin(role, pin)?;
    let id = next_id(conn, "users", counter_no)?;
    let perms = match role {
        Role::Owner => serde_json::to_string(&Permissions::all())?,
        Role::Cashier => serde_json::to_string(&Permissions {
            pos_sale: true,
            ..Permissions::default()
        })?,
    };
    conn.execute(
        "INSERT INTO users(id, username, full_name, role, pin_hash, permissions_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, username.trim(), full_name.trim(), role.as_str(), hash_pin(pin)?, perms, now],
    )?;
    Ok(id)
}

struct UserRow {
    id: i64,
    username: String,
    full_name: String,
    role: Role,
    pin_hash: String,
    permissions_json: String,
    failed_attempts: i64,
    lockout_level: i64,
    locked_until: Option<String>,
    is_active: bool,
}

fn load_row(conn: &Connection, where_sql: &str, key: rusqlite::types::Value) -> Result<Option<UserRow>> {
    let sql = format!(
        "SELECT id, username, full_name, role, pin_hash, permissions_json, failed_attempts, lockout_level, locked_until, is_active FROM users WHERE {where_sql}"
    );
    Ok(conn
        .query_row(&sql, params![key], |r| {
            Ok(UserRow {
                id: r.get(0)?,
                username: r.get(1)?,
                full_name: r.get(2)?,
                role: Role::parse(&r.get::<_, String>(3)?),
                pin_hash: r.get(4)?,
                permissions_json: r.get(5)?,
                failed_attempts: r.get(6)?,
                lockout_level: r.get(7)?,
                locked_until: r.get(8)?,
                is_active: r.get::<_, i64>(9)? == 1,
            })
        })
        .optional()?)
}

fn to_user(row: &UserRow) -> Result<AuthUser> {
    Ok(AuthUser {
        id: row.id,
        username: row.username.clone(),
        full_name: row.full_name.clone(),
        role: row.role,
        permissions: serde_json::from_str(&row.permissions_json)?,
    })
}

/// Shared PIN check for login and unlock. Maintains the failure counters and writes audit rows.
fn check_pin(conn: &Connection, env: &Env, row: &UserRow, pin: &str, now: &str, event_prefix: &str) -> Result<AuthUser> {
    if !row.is_active {
        return Err(AuthError::Inactive.into());
    }
    if let Some(until) = &row.locked_until {
        if diff_secs(until, now)? > 0 {
            return Err(AuthError::Locked { until: until.clone() }.into());
        }
    }
    if verify_pin(&row.pin_hash, pin) {
        conn.execute(
            "UPDATE users SET failed_attempts = 0, lockout_level = 0, locked_until = NULL, last_login_at = ?1 WHERE id = ?2",
            params![now, row.id],
        )?;
        return to_user(row);
    }
    let attempts = row.failed_attempts + 1;
    if attempts >= MAX_FAILURES {
        let level = row.lockout_level + 1;
        let until = add_secs(now, lock_minutes(level) * 60)?;
        conn.execute(
            "UPDATE users SET failed_attempts = 0, lockout_level = ?1, locked_until = ?2 WHERE id = ?3",
            params![level, until, row.id],
        )?;
        audit::log(
            conn,
            env,
            &format!("{event_prefix}_USER_LOCKED"),
            Some(row.id),
            &row.username,
            &format!("locked until {until} UTC (level {level})"),
            now,
        )?;
        return Err(AuthError::Locked { until }.into());
    }
    conn.execute("UPDATE users SET failed_attempts = ?1 WHERE id = ?2", params![attempts, row.id])?;
    audit::log(
        conn,
        env,
        &format!("{event_prefix}_FAILED"),
        Some(row.id),
        &row.username,
        &format!("failed attempt {attempts} of {MAX_FAILURES}"),
        now,
    )?;
    Err(AuthError::Invalid {
        attempts_left: Some(MAX_FAILURES - attempts),
    }
    .into())
}

fn keep_auth_effects(e: &CoreError) -> bool {
    matches!(e, CoreError::Auth(_))
}

/// The user as stored now, or `None` when missing or inactive.
pub fn reload_user(conn: &Connection, user_id: i64) -> Result<Option<AuthUser>> {
    match load_row(conn, "id = ?1", user_id.into())? {
        Some(row) if row.is_active => Ok(Some(to_user(&row)?)),
        _ => Ok(None),
    }
}

pub fn login(conn: &Connection, env: &Env, username: &str, pin: &str, now: &str) -> Result<AuthUser> {
    crate::db::atomic(conn, keep_auth_effects, || {
        let row = load_row(conn, "username = ?1", username.trim().to_string().into())?.ok_or(AuthError::Invalid { attempts_left: None })?;
        let user = check_pin(conn, env, &row, pin, now, "LOGIN")?;
        audit::log(conn, env, "LOGIN_OK", Some(user.id), &user.username, "", now)?;
        Ok(user)
    })
}

/// Re-checks a known user's PIN (Lock Shield unlock, Owner PIN approvals).
pub fn verify_user_pin(conn: &Connection, env: &Env, user_id: i64, pin: &str, now: &str) -> Result<AuthUser> {
    crate::db::atomic(conn, keep_auth_effects, || {
        let row = load_row(conn, "id = ?1", user_id.into())?.ok_or(AuthError::Invalid { attempts_left: None })?;
        check_pin(conn, env, &row, pin, now, "PIN_CHECK")
    })
}

/// Owner-PIN approval for sensitive actions: succeeds only for an active OWNER, and is always audit-logged.
pub fn approve_with_owner_pin(
    conn: &Connection,
    env: &Env,
    owner_id: i64,
    pin: &str,
    action: &str,
    reference: &str,
    now: &str,
) -> Result<()> {
    crate::db::atomic(conn, keep_auth_effects, || {
        let u = verify_user_pin(conn, env, owner_id, pin, now)?;
        if !u.is_owner() {
            return Err(AuthError::Invalid { attempts_left: None }.into());
        }
        audit::log(conn, env, "OWNER_APPROVAL", Some(owner_id), reference, action, now)?;
        Ok(())
    })
}

/// Sets a new PIN and clears lockout state (used by Owner PIN recovery and PIN changes).
pub fn set_pin(conn: &Connection, user_id: i64, role: Role, new_pin: &str) -> Result<()> {
    validate_pin(role, new_pin)?;
    conn.execute(
        "UPDATE users SET pin_hash = ?1, failed_attempts = 0, lockout_level = 0, locked_until = NULL WHERE id = ?2",
        params![hash_pin(new_pin)?, user_id],
    )?;
    Ok(())
}

pub fn first_owner_id(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM users WHERE role = 'OWNER' AND is_active = 1 ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
}

/// EA-33: audit events written when a user is locked after `MAX_FAILURES` wrong PINs (login or PIN check).
const LOCK_EVENTS: &str = "'LOGIN_USER_LOCKED', 'PIN_CHECK_USER_LOCKED'";
/// EA-33: audit event written when the Owner marks the lockout alerts as seen.
pub const PIN_LOCK_ALERT_SEEN: &str = "PIN_LOCK_ALERT_SEEN";
/// At most this many alerts are listed (newest first); the Owner's "seen" clears all of them.
const MAX_ALERTS: i64 = 20;

/// One cashier PIN lockout the Owner has not marked as seen yet.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PinLockAlert {
    pub username: String,
    pub full_name: String,
    /// UTC time of the lock (the audit row's `created_at`).
    pub at: String,
    /// "locked until ... UTC (level N)", as written in the audit row.
    pub details: String,
}

fn lock_alert_sql(select: &str, tail: &str) -> String {
    format!(
        "SELECT {select} FROM audit_log a JOIN users u ON u.id = a.user_id
         WHERE a.event_type IN ({LOCK_EVENTS}) AND u.role = 'CASHIER'
           AND a.created_at > COALESCE((SELECT max(created_at) FROM audit_log WHERE event_type = '{PIN_LOCK_ALERT_SEEN}'), '')
         {tail}"
    )
}

/// EA-33: cashier lockouts since the Owner last marked them seen, newest first (read only; from the audit trail, so
/// a lock written on another counter shows here once LAN sync has brought its audit row).
pub fn pin_lock_alerts(conn: &Connection) -> Result<Vec<PinLockAlert>> {
    let sql = lock_alert_sql(
        "u.username, u.full_name, a.created_at, a.details",
        "ORDER BY a.created_at DESC, a.id DESC LIMIT ?1",
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st
        .query_map(params![MAX_ALERTS], |r| {
            Ok(PinLockAlert {
                username: r.get(0)?,
                full_name: r.get(1)?,
                at: r.get(2)?,
                details: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// EA-33: the Owner marks every open lockout alert as seen. Owner only; writes one audit row with the count.
/// Returns how many alerts were cleared.
pub fn ack_pin_lock_alerts(conn: &Connection, env: &Env, u: &AuthUser, now: &str) -> Result<i64> {
    crate::perms::owner(u, "marking PIN lockout alerts as seen")?;
    crate::db::atomic(
        conn,
        |_| false,
        || {
            let n: i64 = conn.query_row(&lock_alert_sql("count(*)", ""), [], |r| r.get(0))?;
            audit::log(
                conn,
                env,
                PIN_LOCK_ALERT_SEEN,
                Some(u.id),
                "",
                &format!("{n} cashier PIN lockout(s) seen"),
                now,
            )?;
            Ok(n)
        },
    )
}
