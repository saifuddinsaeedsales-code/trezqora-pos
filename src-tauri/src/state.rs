use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use trezqora_core::app::{self, AppPaths, CoreContext};
use trezqora_core::lan::PairingSession;
use trezqora_core::license;
use trezqora_core::machine::{HardwareProbe, MachineId, SystemProbe};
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
    if g.boot != Boot::NotBooted {
        return;
    }
    let probe = SystemProbe;
    g.machine = Some(MachineId::from_parts(&probe.probe()));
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
