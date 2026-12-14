//! Small helpers: hex, UTC timestamps, injectable clock.
use crate::{CoreError, Result};
use chrono::{Duration, NaiveDate, NaiveDateTime, Utc};
use std::sync::{Arc, Mutex};

pub const TS_FMT: &str = "%Y-%m-%d %H:%M:%S";

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn hex_decode(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return Err(CoreError::Invalid("bad hex length".into()));
    }
    let nib = |c: u8| -> Result<u8> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(CoreError::Invalid("bad hex digit".into())),
        }
    };
    s.as_bytes().chunks(2).map(|p| Ok((nib(p[0])? << 4) | nib(p[1])?)).collect()
}

/// EA-05: writes `data` to `tmp`, flushes it to disk (fsync), then renames it over `path`, so a power cut never leaves
/// an empty or half-written `path`: the old file or the complete new one is there. On Unix the folder entry is
/// flushed too (best effort). On Windows the rename itself is journaled by NTFS; folders cannot be fsynced there.
pub fn write_durable(path: &std::path::Path, tmp: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(tmp)?;
    f.write_all(data)?;
    sync_and_rename(f, tmp, path)
}

/// EA-05 / EA-06: flushes an already written `tmp` file to disk (fsync), then renames it over `path` and flushes the
/// folder entry (Unix, best effort).
pub fn sync_and_rename(file: std::fs::File, tmp: &std::path::Path, path: &std::path::Path) -> Result<()> {
    file.sync_all()?;
    drop(file);
    crate::test_seams::durable_synced(tmp);
    std::fs::rename(tmp, path)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(if dir.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            dir
        }) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

pub fn parse_ts(s: &str) -> Result<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, TS_FMT).map_err(|_| CoreError::Invalid(format!("bad timestamp: {s}")))
}

pub fn fmt_ts(t: NaiveDateTime) -> String {
    t.format(TS_FMT).to_string()
}

pub fn add_secs(ts: &str, secs: i64) -> Result<String> {
    Ok(fmt_ts(parse_ts(ts)? + Duration::seconds(secs)))
}

/// `a - b` in whole seconds.
pub fn diff_secs(a: &str, b: &str) -> Result<i64> {
    Ok((parse_ts(a)? - parse_ts(b)?).num_seconds())
}

pub fn date_part(ts: &str) -> &str {
    ts.get(..10).unwrap_or(ts)
}

pub fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| CoreError::Invalid(format!("bad date: {s}")))
}

/// Whole days `a - b`.
pub fn diff_days(a: &str, b: &str) -> Result<i64> {
    Ok((parse_date(a)? - parse_date(b)?).num_days())
}

pub trait Clock: Send + Sync {
    fn now_utc(&self) -> String;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now_utc(&self) -> String {
        Utc::now().format(TS_FMT).to_string()
    }
}

/// Test clock whose time can be moved.
#[derive(Clone)]
pub struct FixedClock(Arc<Mutex<String>>);
impl FixedClock {
    pub fn new(ts: &str) -> Self {
        FixedClock(Arc::new(Mutex::new(ts.to_string())))
    }
    pub fn set(&self, ts: &str) {
        if let Ok(mut g) = self.0.lock() {
            *g = ts.to_string();
        }
    }
    pub fn advance(&self, secs: i64) {
        if let Ok(mut g) = self.0.lock() {
            if let Ok(n) = add_secs(&g, secs) {
                *g = n;
            }
        }
    }
}
impl Clock for FixedClock {
    fn now_utc(&self) -> String {
        self.0.lock().map(|g| g.clone()).unwrap_or_default()
    }
}
