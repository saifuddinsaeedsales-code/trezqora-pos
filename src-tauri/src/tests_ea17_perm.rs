//! EA-17: command-layer permission coverage, without a new dependency.
//!
//! Two layers:
//! 1. Every `#[tauri::command]` in the command files must re-check the session in its own body
//!    (`td_ctx`, `require_user`, `require_owner`), unless it is on the reviewed pre-login list
//!    below, where each entry says what gates it instead. A new command without a guard fails here.
//! 2. The shared gate `td_ctx` refuses when nobody is signed in, when the session is locked, and
//!    when the system is not ready.
use crate::commands::td_ctx;
use crate::state::{AppState, Inner};
use std::path::PathBuf;
use trezqora_core::app::AppPaths;

const SOURCES: [(&str, &str); 3] = [
    ("commands.rs", include_str!("commands.rs")),
    ("tv_cmd.rs", include_str!("tv_cmd.rs")),
    ("settings_cmd.rs", include_str!("settings_cmd.rs")),
];

/// Session guards accepted in a command body.
const GUARDS: [&str; 3] = ["td_ctx(", "require_user(", "require_owner("];

/// Commands that run before sign-in or outside a session, each gated another way (reviewed for EA-17).
const PRE_LOGIN: [(&str, &str); 14] = [
    ("app_status", "read-only boot status, no records"),
    (
        "run_wizard",
        "first-time setup only; refused once initialised or after an interrupted restore",
    ),
    ("login", "checks the user's PIN and lockout"),
    ("logout", "only ends the current session"),
    ("lock_session", "only locks the current session"),
    ("unlock_session", "checks the signed-in user's PIN"),
    ("recovery_challenge", "returns a challenge code only; no records"),
    ("reset_owner_pin", "needs a vendor-signed recovery token"),
    ("unlock_clock", "needs the Owner PIN and a vendor-signed token"),
    (
        "rehost_installation",
        "only when boot is HardwareMismatch; needs a vendor-signed token",
    ),
    (
        "unlock_key_with_recovery_code",
        "only when boot is KeyLocked; needs the Owner recovery code",
    ),
    (
        "restore_from_backup",
        "pre-login restore: needs the backup password; warns and asks for confirmation",
    ),
    ("lan_discover", "lists shops on the network; no records"),
    ("join_shop", "only when boot is NotSetup; needs the pairing code"),
];

/// (file, command name, body) for every `#[tauri::command]` function.
fn commands() -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    for (file, src) in SOURCES {
        let mut rest = src;
        while let Some(i) = rest.find("#[tauri::command]") {
            rest = &rest[i + "#[tauri::command]".len()..];
            let fn_at = rest.find("fn ").expect("command without fn");
            let name: String = rest[fn_at + 3..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let open = rest.find('{').expect("command without body");
            let mut depth = 0usize;
            let mut end = open;
            for (k, c) in rest[open..].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + k;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            out.push((file, name, rest[open..=end].to_string()));
        }
    }
    out
}

#[test]
fn every_command_rechecks_the_session_or_is_a_reviewed_pre_login_command() {
    let all = commands();
    assert!(all.len() >= 100, "parser found only {} commands", all.len());
    let mut missing = Vec::new();
    for (file, name, body) in &all {
        let guarded = GUARDS.iter().any(|g| body.contains(g));
        let reviewed = PRE_LOGIN.iter().any(|(n, _)| n == name);
        if !guarded && !reviewed {
            missing.push(format!("{file}:{name}"));
        }
    }
    assert!(missing.is_empty(), "commands with no session check: {missing:?}");
}

#[test]
fn the_pre_login_list_has_no_stale_entries() {
    let all = commands();
    for (n, why) in PRE_LOGIN {
        assert!(!why.is_empty());
        let found = all.iter().find(|(_, name, _)| name == n);
        assert!(found.is_some(), "{n} is on the pre-login list but is not a command");
    }
}

#[test]
fn every_command_is_registered_with_tauri() {
    let lib = include_str!("lib.rs");
    for (file, name, _) in commands() {
        let module = file.trim_end_matches(".rs");
        assert!(
            lib.contains(&format!("{module}::{name},")),
            "{module}::{name} is not registered in lib.rs"
        );
    }
}

fn inner(name: &str) -> (PathBuf, Inner) {
    let base = std::env::temp_dir().join(format!("trezqora-ea17-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let paths = AppPaths {
        data_dir: base.join("Data"),
        anchor_dir: base.join("Anchor"),
        fallback_backup_dir: base.join("Backups"),
    };
    (base, AppState::new(paths).0.into_inner().expect("fresh state"))
}

#[test]
fn td_ctx_refuses_when_nobody_is_signed_in() {
    let (base, g) = inner("nouser");
    let e = td_ctx(&g).err().expect("must refuse");
    assert!(e.contains("not logged in"), "{e}");
    let _ = std::fs::remove_dir_all(base);
}

fn cashier() -> trezqora_core::auth::AuthUser {
    trezqora_core::auth::AuthUser {
        id: 2,
        username: "cashier".into(),
        full_name: "Test Cashier".into(),
        role: trezqora_core::auth::Role::Cashier,
        permissions: Default::default(),
    }
}

#[test]
fn td_ctx_refuses_a_locked_session() {
    let (base, mut g) = inner("locked");
    g.session.login(cashier());
    g.session.lock();
    let e = td_ctx(&g).err().expect("must refuse");
    assert!(e.contains("session is locked"), "{e}");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn td_ctx_refuses_when_the_system_is_not_ready() {
    let (base, mut g) = inner("notready");
    g.session.login(cashier());
    assert!(g.ctx.is_none());
    let e = td_ctx(&g).err().expect("must refuse");
    assert!(e.contains("the system is not ready"), "{e}");
    let _ = std::fs::remove_dir_all(base);
}
