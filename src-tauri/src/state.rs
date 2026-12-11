use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use trezqora_core::app::{self, AppPaths, CoreContext};
use trezqora_core::lan::PairingSession;
use trezqora_core::license;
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
        g.boot = Boot::NotSetup;
        return;
    }
    let pk = match license::vendor_public_key() {
        Ok(k) => k,
        Err(e) => {
            g.boot = Boot::Failed(e.to_string());
            return;
        }
    };
    match app::open_app(&g.paths, &probe, &pk, &g.clock) {
        Ok(ctx) => {
            g.ctx = Some(ctx);
            g.boot = Boot::Ready;
        }
        Err(CoreError::HardwareMismatch) => g.boot = Boot::HardwareMismatch,
        Err(e) => g.boot = Boot::Failed(e.to_string()),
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
}
