//! One TREZQORA per Windows user (DECISIONS.md, Windows PC fixes, 11 Dec 2026). Before the Tauri builder runs, the
//! app takes an exclusive lock (std `File::try_lock`) on `%LOCALAPPDATA%\TREZQORA\instance.lock`. A second start
//! that finds the lock held brings the running window forward and exits without opening the database or starting
//! workers. Any other lock problem (no folder, read-only disk, ...) never stops the shop from opening.
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// The lock file. The OS frees the lock when the holding process exits or crashes, so a stale file never blocks.
pub const LOCK_FILE: &str = "instance.lock";
/// The holder's process id, written after the lock is taken, so a second start can find the window to bring forward.
pub const PID_FILE: &str = "instance.pid";

pub enum Instance {
    /// This process holds the lock; keep the file open for the life of the process.
    First { _lock: File },
    /// Another TREZQORA already holds the lock.
    Second,
    /// The lock could not be checked; the app opens normally.
    Unchecked,
}

/// `%LOCALAPPDATA%\TREZQORA`, the same folder `state::resolve_paths` uses. `None` when the variable is not set.
pub fn lock_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|v| PathBuf::from(v).join("TREZQORA"))
}

pub fn acquire(dir: &Path) -> Instance {
    if std::fs::create_dir_all(dir).is_err() {
        return Instance::Unchecked;
    }
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))
    {
        Ok(f) => f,
        Err(_) => return Instance::Unchecked,
    };
    match file.try_lock() {
        Ok(()) => {
            // Best effort: without it a second start still exits, it just cannot bring this window forward.
            let _ = std::fs::write(dir.join(PID_FILE), std::process::id().to_string());
            Instance::First { _lock: file }
        }
        Err(TryLockError::WouldBlock) => Instance::Second,
        Err(TryLockError::Error(_)) => Instance::Unchecked,
    }
}

/// Process id of the instance that holds the lock, if it recorded one.
pub fn holder_pid(dir: &Path) -> Option<u32> {
    std::fs::read_to_string(dir.join(PID_FILE)).ok()?.trim().parse().ok()
}

/// Restores and brings forward the visible top-level window of process `pid`. Best effort: Windows may only
/// flash the taskbar button if it refuses to change the foreground window.
#[cfg(windows)]
pub fn focus_existing(pid: u32) {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
    };

    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut Search` passed to `EnumWindows` below, alive for the whole enumeration.
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut owner_pid = 0u32;
        // SAFETY: plain Win32 queries on a window handle supplied by `EnumWindows`.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
            if owner_pid == search.pid && IsWindowVisible(hwnd).as_bool() && GetWindow(hwnd, GW_OWNER).is_err() {
                search.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    let mut search = Search { pid, found: None };
    // SAFETY: the callback only reads window data and writes into `search`, which outlives the call. The result
    // is ignored on purpose: stopping early (window found) is reported as an error by EnumWindows.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
        if let Some(hwnd) = search.found {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
pub fn focus_existing(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trezqora-single-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn second_start_sees_the_lock_and_the_holder_pid() {
        let dir = fresh("second");
        let first = acquire(&dir);
        assert!(matches!(first, Instance::First { .. }), "the first start must take the lock");
        assert_eq!(holder_pid(&dir), Some(std::process::id()));
        assert!(matches!(acquire(&dir), Instance::Second), "a second start must see the lock held");
        drop(first);
        assert!(
            matches!(acquire(&dir), Instance::First { .. }),
            "the lock is free again once the holder is gone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_problem_never_blocks_the_shop() {
        // The "folder" is a file, so the lock file cannot be created: the app must open normally.
        let base = fresh("blocked");
        std::fs::create_dir_all(&base).unwrap();
        let not_a_dir = base.join("file");
        std::fs::write(&not_a_dir, b"x").unwrap();
        assert!(matches!(acquire(&not_a_dir.join("TREZQORA")), Instance::Unchecked));
        assert!(matches!(acquire(&not_a_dir), Instance::Unchecked));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_or_garbled_pid_file_gives_no_pid() {
        let dir = fresh("pid");
        assert_eq!(holder_pid(&dir), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(PID_FILE), b"not a number").unwrap();
        assert_eq!(holder_pid(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
