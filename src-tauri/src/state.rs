use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use trezqora_core::app::{self, AppPaths, CoreContext};
use trezqora_core::lan::PairingSession;
use trezqora_core::license::{self, LicenseError};
use trezqora_core::machine::{FixedProbe, HardwareProbe, MachineId, SystemProbe};
use trezqora_core::session::Session;
use trezqora_core::util::SystemClock;
use trezqora_core::CoreError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Boot {
    NotBooted,
    NotSetup,
    Ready,
    HardwareMismatch,
    /// EA-01: this Windows user cannot open the database key; the recovery code opens it (`unlock_key`).
    KeyLocked,
    Failed(String),
}

pub struct Inner {
    pub paths: AppPaths,
    pub boot: Boot,
    pub ctx: Option<CoreContext>,
    pub session: Session,
    pub machine: Option<MachineId>,
    pub clock: SystemClock,
    /// Stage 6 LAN: open pairing window (primary) and the running sync server. The replay guard and the paired
    /// counters' keys live in `lan_net::Gate`, outside this lock (audit fix 3e).
    pub pairing: Option<PairingSession>,
    pub server: Option<crate::lan_net::ServerHandle>,
    pub last_sync: Option<crate::lan_net::SyncStatus>,
}

pub struct AppState(pub Mutex<Inner>);

impl AppState {
    /// EA-04: the state lock for every command, LAN handler and worker. A panic while another caller held it
    /// poisons the mutex; instead of failing every later command until a restart, the lock is taken back, any
    /// transaction the panicking command left open is rolled back, and the poison mark is cleared. If that rollback
    /// fails the installation is closed (not ready, restart needed) so no later write can run inside the left-over
    /// transaction. Never returns `Err`; the `LockResult` keeps the call sites unchanged.
    pub fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Inner>> {
        match self.0.lock() {
            Ok(g) => Ok(g),
            Err(poisoned) => {
                let mut g = poisoned.into_inner();
                let failed = g
                    .ctx
                    .as_ref()
                    .is_some_and(|ctx| trezqora_core::db::recover_after_panic(&ctx.conn).is_err());
                if failed {
                    g.ctx = None;
                    g.boot = Boot::Failed("an internal error stopped the database; please restart TREZQORA".into());
                }
                self.0.clear_poison();
                Ok(g)
            }
        }
    }

    pub fn new(paths: AppPaths) -> Self {
        AppState(Mutex::new(Inner {
            paths,
            boot: Boot::NotBooted,
            ctx: None,
            session: Session::new(),
            machine: None,
            clock: SystemClock,
            pairing: None,
            server: None,
            last_sync: None,
        }))
    }
}

/// %LOCALAPPDATA%\TREZQORA\Data, %PROGRAMDATA%\TREZQORA (anchor), %LOCALAPPDATA%\TREZQORA\Backups (fallback).
pub fn resolve_paths(app: &AppHandle) -> Result<AppPaths, Box<dyn std::error::Error>> {
    let local: PathBuf = match std::env::var_os("LOCALAPPDATA") {
        Some(v) => PathBuf::from(v).join("TREZQORA"),
        None => app.path().app_local_data_dir()?,
    };
    let anchor: PathBuf = match std::env::var_os("PROGRAMDATA") {
        Some(v) => PathBuf::from(v).join("TREZQORA"),
        None => local.join("Anchor"),
    };
    Ok(AppPaths {
        data_dir: local.join("Data"),
        anchor_dir: anchor,
        fallback_backup_dir: local.join("Backups"),
    })
}

/// Opens the installation once (lazily, off the UI thread because commands are async). Safe to call repeatedly.
pub fn ensure_boot(g: &mut Inner) {
    ensure_boot_with(g, &SystemProbe)
}

fn ensure_boot_with(g: &mut Inner, probe: &dyn HardwareProbe) {
    if g.boot != Boot::NotBooted {
        return;
    }
    // The probe is slow on Windows (one PowerShell call), so it runs once per boot; `open_app` gets the same parts
    // from memory and applies the same licence and machine-binding checks to them. Nothing is written to disk.
    let parts = probe.probe();
    g.machine = Some(MachineId::from_parts(&parts));
    let probe = FixedProbe(parts);
    if !app::is_initialized(&g.paths) {
        // EA-36: leftovers of an interrupted restore are not a new computer.
        g.boot = match app::interrupted_restore(&g.paths) {
            Some(m) => Boot::Failed(m),
            None => Boot::NotSetup,
        };
        return;
    }
    let pk = match license::vendor_public_key() {
        Ok(k) => k,
        Err(e) => {
            g.boot = Boot::Failed(e.to_string());
            return;
        }
    };
    // EA-01: the key is locked for the current Windows user (DPAPI); an older hardware-only keyring is upgraded here.
    let (ctx, boot) = boot_result(app::open_app_with(&g.paths, &probe, crate::dpapi::protector(), &pk, &g.clock));
    g.ctx = ctx;
    g.boot = boot;
}

/// Item 7 (new-PC disaster recovery): after a restore on a new computer the keyring opens with this PC's hardware,
/// but the licence still names the old PC (`WrongMachine`). That is the same situation as a hardware change, so it
/// goes to the rehost screen (recovery code + licence for this machine ID) instead of a dead end. Every other
/// licence error (bad signature, expired, ...) still stops the start as before.
fn boot_result(r: Result<CoreContext, CoreError>) -> (Option<CoreContext>, Boot) {
    match r {
        Ok(ctx) => (Some(ctx), Boot::Ready),
        Err(CoreError::HardwareMismatch) | Err(CoreError::License(LicenseError::WrongMachine)) => (None, Boot::HardwareMismatch),
        Err(CoreError::KeyLocked) => (None, Boot::KeyLocked),
        Err(e) => (None, Boot::Failed(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use trezqora_core::machine::MachineParts;

    /// Counts how often the (slow, PowerShell on Windows) hardware probe runs.
    struct CountingProbe(AtomicUsize);
    impl HardwareProbe for CountingProbe {
        fn probe(&self) -> MachineParts {
            self.0.fetch_add(1, Ordering::SeqCst);
            MachineParts {
                board: Some("BOARD-UUID-1".into()),
                cpu: Some("CPU-ID-1".into()),
                disk: Some("DISK-SERIAL-1".into()),
            }
        }
    }

    fn inner(name: &str) -> (PathBuf, Inner) {
        let base = std::env::temp_dir().join(format!("trezqora-boot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let paths = AppPaths {
            data_dir: base.join("Data"),
            anchor_dir: base.join("Anchor"),
            fallback_backup_dir: base.join("Backups"),
        };
        let g = AppState::new(paths).0.into_inner().unwrap();
        (base, g)
    }

    #[test]
    fn one_boot_probes_the_hardware_exactly_once() {
        // A set-up installation (keyring and database present) goes on to `open_app`, which needs the machine id
        // too. The files are not a real installation, so the boot fails after the probe; only the count matters.
        let (base, mut g) = inner("setup");
        std::fs::create_dir_all(&g.paths.data_dir).unwrap();
        std::fs::write(g.paths.keyring_path(), b"{}").unwrap();
        std::fs::write(g.paths.db_path(), b"").unwrap();
        let probe = CountingProbe(AtomicUsize::new(0));
        ensure_boot_with(&mut g, &probe);
        assert_eq!(probe.0.load(Ordering::SeqCst), 1, "one boot must run the hardware probe once");
        assert!(matches!(g.boot, Boot::Failed(_)));
        assert_eq!(g.machine, Some(MachineId::from_parts(&probe.probe())));
        // Calling again in the same boot never probes again.
        let before = probe.0.load(Ordering::SeqCst);
        ensure_boot_with(&mut g, &probe);
        assert_eq!(probe.0.load(Ordering::SeqCst), before);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_licence_for_another_pc_goes_to_rehost_other_licence_errors_stop() {
        // After a new-PC restore the keyring opens but the licence names the old PC: rehost, not a dead end.
        assert_eq!(
            boot_result(Err(CoreError::License(LicenseError::WrongMachine))).1,
            Boot::HardwareMismatch
        );
        assert_eq!(boot_result(Err(CoreError::HardwareMismatch)).1, Boot::HardwareMismatch);
        for e in [LicenseError::BadSignature, LicenseError::BadPlan] {
            let (ctx, boot) = boot_result(Err(CoreError::License(e)));
            assert!(ctx.is_none());
            assert!(matches!(boot, Boot::Failed(_)), "{boot:?}");
        }
    }

    /// EA-01: a key this Windows user cannot open goes to the recovery-code screen, not to rehost or a dead end.
    #[test]
    fn a_locked_key_goes_to_the_recovery_code_screen() {
        assert_eq!(boot_result(Err(CoreError::KeyLocked)).1, Boot::KeyLocked);
    }

    #[test]
    fn a_computer_not_set_up_probes_once_too() {
        let (base, mut g) = inner("fresh");
        let probe = CountingProbe(AtomicUsize::new(0));
        ensure_boot_with(&mut g, &probe);
        ensure_boot_with(&mut g, &probe);
        assert_eq!(probe.0.load(Ordering::SeqCst), 1);
        assert_eq!(g.boot, Boot::NotSetup);
        assert!(g.machine.is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// EA-04: a panic while a command held the state lock poisons it. The next caller gets the lock back instead of
    /// "state is unavailable" on every command until a restart.
    #[test]
    fn a_poisoned_state_lock_is_recovered_by_the_next_caller() {
        let (base, g) = inner("poison");
        let state = std::sync::Arc::new(AppState(Mutex::new(g)));
        let s2 = state.clone();
        let r = std::thread::spawn(move || {
            let _g = s2.0.lock().unwrap();
            panic!("simulated panic inside a command");
        })
        .join();
        assert!(r.is_err(), "the helper thread panicked while holding the lock");
        assert!(state.0.is_poisoned());
        let g = state.lock().expect("the next command gets the state back");
        assert_eq!(g.boot, Boot::NotBooted, "the state is the same as before the panic");
        drop(g);
        assert!(!state.0.is_poisoned(), "the poison mark is cleared");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// EA-36: leftovers of a restore cut by a power failure (previous data renamed `*.pre-restore-*`, no live
    /// database) must not open the First-Time Wizard; the start screen explains and offers Restore from backup.
    #[test]
    fn an_interrupted_restore_is_not_shown_as_a_new_computer() {
        let (base, mut g) = inner("interrupted");
        std::fs::create_dir_all(&g.paths.data_dir).unwrap();
        std::fs::write(g.paths.data_dir.join("trezqora.pre-restore-20261212100000"), b"old").unwrap();
        let probe = CountingProbe(AtomicUsize::new(0));
        ensure_boot_with(&mut g, &probe);
        match &g.boot {
            Boot::Failed(m) => assert!(m.contains("restore was interrupted"), "{m}"),
            other => panic!("expected the interrupted-restore message, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
