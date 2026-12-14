//! Encrypted SQLite (SQLCipher AES-256) connection setup.
use crate::util::hex_encode;
use crate::{CoreError, Result};
use rusqlite::Connection;
use std::path::Path;
use zeroize::Zeroizing;

/// The 32-byte database master key. Cleared from memory on drop.
pub type DbKey = Zeroizing<[u8; 32]>;

fn apply_key(conn: &Connection, key: &[u8; 32]) -> Result<()> {
    let hex = Zeroizing::new(hex_encode(key));
    let sql = Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", hex.as_str()));
    conn.execute_batch(sql.as_str())?;
    // Any read forces SQLCipher to decrypt page 1; a wrong key fails here.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|_| CoreError::WrongKey)?;
    Ok(())
}

fn apply_pragmas(conn: &Connection) -> Result<()> {
    // journal_mode returns a row, so read it instead of executing blindly.
    let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    conn.execute_batch(
        "PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 268435456;
         PRAGMA cache_size = -64000;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

pub fn open(path: &Path, key: &[u8; 32]) -> Result<Connection> {
    let conn = Connection::open(path)?;
    apply_key(&conn, key)?;
    apply_pragmas(&conn)?;
    Ok(conn)
}

/// In-memory encrypted database (tests and tools).
pub fn open_in_memory(key: &[u8; 32]) -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    apply_key(&conn, key)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(conn)
}

/// Open a file that may have been copied from another machine (backups); same key rules.
pub fn open_readonly_check(path: &Path, key: &[u8; 32]) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    apply_key(&conn, key)?;
    Ok(conn)
}

/// Everything needed to open a second, read-only connection to the same encrypted database file (R0, F-05).
/// Heavy read-only work (backup snapshot, verifier) opens its own connection from this handle and runs without the
/// application lock; in WAL mode a reader never blocks the writer and the writer never blocks a reader.
/// The key copy is cleared from memory on drop.
pub struct ReadHandle {
    path: std::path::PathBuf,
    key: DbKey,
}

impl ReadHandle {
    pub fn new(path: &Path, key: &[u8; 32]) -> Self {
        ReadHandle {
            path: path.to_path_buf(),
            key: Zeroizing::new(*key),
        }
    }

    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }

    /// A read-only connection (the engine refuses every write on it). `busy_timeout` covers the rare moment a
    /// checkpoint needs the WAL index.
    pub fn open(&self) -> Result<Connection> {
        let conn = Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        apply_key(&conn, &self.key)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;")?;
        Ok(conn)
    }
}

/// EA-04: after a panic in a command that held this connection, rolls back any transaction or SAVEPOINT it left
/// open, so the half-done work is dropped and the next command does not run nested inside it.
pub fn recover_after_panic(conn: &Connection) -> Result<()> {
    if !conn.is_autocommit() {
        conn.execute_batch("ROLLBACK")?;
    }
    Ok(())
}

/// Runs `f` inside a SAVEPOINT (works whether or not an outer transaction exists). The work is kept when `f`
/// succeeds or when `keep_on_err` says the error still has effects that must persist (e.g. a failed-PIN counter);
/// otherwise it is rolled back. Keeps multi-statement writes atomic without needing `&mut Connection`.
pub fn atomic<T>(conn: &Connection, keep_on_err: impl Fn(&CoreError) -> bool, f: impl FnOnce() -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT tz_atomic")?;
    let r = f();
    let keep = match &r {
        Ok(_) => true,
        Err(e) => keep_on_err(e),
    };
    conn.execute_batch(if keep {
        "RELEASE tz_atomic"
    } else {
        "ROLLBACK TO tz_atomic; RELEASE tz_atomic"
    })?;
    r
}

/// Every posting runs through here (audit fix B1): one SAVEPOINT that first runs the shared posting guard
/// (licence validity/grace and the monotonic clock, checked against `now` and the stored state, not a boot-time
/// copy), then the work, then raises `highest_tx_timestamp`. A refusal rolls everything back: no partial rows.
pub fn posting<T>(
    conn: &Connection,
    env: &crate::audit::Env,
    now: &str,
    keep_on_err: impl Fn(&CoreError) -> bool,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    atomic(conn, keep_on_err, || {
        crate::guard::on_posting(conn, env, now)?;
        let r = f()?;
        crate::clock::record_tx(conn, now)?;
        Ok(r)
    })
}
