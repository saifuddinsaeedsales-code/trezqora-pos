//! EA-01: the running app must give the core the Windows key lock (`crate::dpapi::protector()`). The core's older
//! entry points without a protector stay for tests and non-Windows builds only; a production call to one of them
//! would write a hardware-only keyring, or fail to open a locked one. This scans the app's own sources.

const SOURCES: [(&str, &str); 7] = [
    ("commands.rs", include_str!("commands.rs")),
    ("tv_cmd.rs", include_str!("tv_cmd.rs")),
    ("settings_cmd.rs", include_str!("settings_cmd.rs")),
    ("state.rs", include_str!("state.rs")),
    ("lan_net.rs", include_str!("lan_net.rs")),
    ("backup_worker.rs", include_str!("backup_worker.rs")),
    ("os.rs", include_str!("os.rs")),
];

/// Core entry points that read or write the keyring without the Windows lock.
const WITHOUT_LOCK: [&str; 8] = [
    "app::open_app(",
    "app::first_time_setup(",
    "app::join_setup(",
    "app::rehost(",
    "restore::restore(",
    "restore::restore_from_backup(",
    "restore::check_backup(",
    "NoProtector",
];

/// The production part of a source file (its `#[cfg(test)]` module, if any, is at the end).
fn production(src: &str) -> &str {
    src.split("#[cfg(test)]").next().unwrap_or(src)
}

#[test]
fn the_app_passes_the_windows_key_lock_to_every_keyring_entry_point() {
    for (file, src) in SOURCES {
        let code = production(src);
        for bad in WITHOUT_LOCK {
            assert!(
                !code.contains(bad),
                "{file} calls {bad}: use the `_with` entry point and crate::dpapi::protector()"
            );
        }
    }
    // Each `_with` entry point the app calls gets the protector as an argument.
    let expected = [
        (
            "commands.rs",
            &["app::first_time_setup_with(", "app::rehost_with(", "app::unlock_key("][..],
        ),
        (
            "tv_cmd.rs",
            &[
                "restore::check_backup_with(",
                "restore::restore_with(",
                "restore::restore_from_backup_with(",
                "app::join_setup_with(",
            ][..],
        ),
        ("state.rs", &["app::open_app_with("][..]),
    ];
    for (file, calls) in expected {
        let code = production(SOURCES.iter().find(|(f, _)| *f == file).map(|(_, s)| *s).unwrap_or(""));
        let mut total = 0;
        for call in calls {
            let n = code.matches(call).count();
            assert!(n >= 1, "{file} no longer calls {call}");
            total += n;
        }
        assert_eq!(
            code.matches("crate::dpapi::protector()").count(),
            total,
            "{file}: one protector() per call"
        );
    }
}
