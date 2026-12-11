# LAST RUN: Windows PC fixes, follow-ups 1 and 2 (11 Dec 2026)

Same branch `claude/determined-bohr-sl4ird` and draft PR #32 (Owner instruction). Earlier run of this PR is kept below.

## Code read first
- Focus ring: `src/index.css:71` `:focus-visible { outline: 3px; outline-offset: 2px }` (5 px outside every field); `.tz-input` `src/index.css:88`; TD01-only fix `src/screens/Td01.tsx:113,116,127,130,139,141` (`gap-1.5`); TV09 "Synced folder" label `src/screens/Settings.tsx:126`.
- Logo: `src/brand/TrezqoraLogo.tsx:2-15` (globe first, muted, opacity 0.65, stroke 1.8; plus on top, larger than the globe). Used at `Shell.tsx:153,164` (white header), `Tx01.tsx:86` (hero), `Login.tsx:36`, `Wizard.tsx:40,61` (white cards). `public/favicon.svg`, `src-tauri/icons/*` (5 files, `tauri.conf.json:30`).
- Banner: `src/screens/BackupBanner.tsx:26-27` showed any non-ok `backupSummary` (`src/lib/settings.ts:71-80`), so "all copies on this PC's data drive" was a permanent top banner.
- Missing folder: `src-tauri/core/src/backup.rs:141-155` `backup_targets` drops a USB/sync folder that does not exist; used by `BackupJob::execute` and `probe_dirs` (`backup.rs:480`); `run_backup_now` `src-tauri/src/commands.rs:310`; `has_off_disk_copy` `core/src/backup_sched.rs:98` counts a configured folder; `backup_status` command `commands.rs:340`; Settings Back up now / Test backup folders `Settings.tsx:70-82`.
- TS01: `src/screens/Ts01.tsx:617-625` `CustomerPicker`: the name came from the search box `q`, Add disabled while `q` empty, nothing said so.

## What changed
1. `index.css`: `.tz-input:focus-visible { outline: 3px solid var(--color-cold); outline-offset: -3px }` (inside the field edge). TD01 `gap-1.5` removed (replaced, as the Owner asked).
2. `TrezqoraLogo.tsx` GlobeCross: both plus paths first inside `<g transform="translate(50 50) scale(0.78) translate(-50 -52)">`, then globe lines `stroke="var(--color-ink)"` stroke 2.4, full opacity. Every use is on a white or light background.
3. `public/favicon.svg`: same drawing in fixed colours plus a white circle (r 47) behind. `npx tauri icon public/favicon.svg -o <scratch>`; only the five existing files copied back (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, `icon.ico`); no new file. `icon.ico` now has 6 sizes (16, 24, 32, 48, 64, 256; the old one also had 128).
4. `settings.ts` new `backupBanner(s)` (null when the only issue is the data-drive reminder); `BackupBanner.tsx` uses it. Existing `backupSummary` texts unchanged.
5. Core `backup.rs`: `FOLDER_NOT_FOUND`, `missing_dirs`, `BackupJob::not_found()` (not passed to `finish`, so no FAILED log row / `BACKUP_FAILED` audit / retry back-off); `probe_dirs` appends not-found rows. `backup_sched.rs`: `BackupStatus.missing_folders` + `missing_folders(dirs)`; `status()` itself makes no file-system call. `commands.rs`: `run_backup_now` appends `job.not_found()` after the lock is released; `backup_status` fills `missing_folders` in `spawn_blocking` after the lock is released.
6. UI: `backupSummary` gains one branch (after failure / no backup / > 24 h) "Not found: ..."; Settings Back up now says "Backup saved to N place(s). Not saved to: ..."; Test backup folders says "NOT found: plug in the USB drive or check the folder". Preview mock treats every configured USB/synced folder as not found (a browser reaches no folder).
7. `Ts01.tsx` CustomerPicker: own `name` state, visible label "New customer name" with `aria-label="Name of the new customer"`, prefilled from the search text when "New customer" is opened; Add uses and requires `name.trim()`.
8. `DECISIONS.md`: two lines (follow-up 1, follow-up 2). No schema, migration or dependency change.

## Tests first (seen failing for the expected reason, then passing)
- Rust `tests_backup_missing.rs` (new): with stubs it failed at `assert_eq!(nf.len(), 2)` (missing folders not reported); now passes; second test guards reachable / unset / empty folders.
- Vitest `backupFolders.test.ts` (new): failed with `backupBanner is not a function` and summary tone `ok`; mock case failed (no `missingFolders`). `pcfix2.build.test.ts` (new): failed on missing `.tz-input:focus-visible`, old logo order/colours, favicon without white circle, TD01 `gap-1.5`, no Name field, Settings without "Not saved to" / "not found", banner not using `backupBanner`.
- Changed existing test (Owner-directed replacement, not weakened): `td01.build.test.ts` "leaves room for the focus ring" asserted the TD01 gap; it now asserts the MedicineForm fields use `.tz-input` and the global rule keeps the ring at offset <= 0.

## Browser preview checks (Playwright, Chromium, `npm run dev`)
- Focus ring gap (ring top minus label text bottom; positive = clear): TD01 Generic formula and TV09 Synced folder: +0.97 px at 1366x768 and 1280x720, +1.45 at 1920x1080, +1.00 at 1024x768 (before: about -4 px, overlap). Ring is 3 px, `:focus-visible` matched.
- Logo checked in the home header and hero; icons checked at 16, 24, 32, 48, 128, 256 on light and dark backgrounds: plus inside the globe, navy lines visible at 16 px.
- TV09 with USB folder `E:\TrezqoraBackups` saved: top banner "Backup reminder: ... Not found: USB folder E:\TrezqoraBackups ..."; Settings bar the same; Test backup folders lists L2_LOCAL writable and L2_USB NOT found; Back up now "Backup saved to 1 place(s). Not saved to: L2_USB ... (folder not found)". Default preview (only data-drive issue): no top banner.
- TS01 (shift opened): search "Ahmed Raza" (invented), New customer: Name prefilled, Add disabled until phone typed, Add creates the Credit Account.

## Gates (Linux container, final tree)
- `cargo fmt --all -- --check` 0; `cargo clippy --all-targets -- -D warnings` 0; `cargo test` 0 (core 270 passed, 8 ignored; app 10 passed; r2b0 baseline 8 passed, 4 ignored).
- `npm run lint` 0; `npm test` 0 (32 files, 153 tests); `npm run build` 0. `pkr_golden.txt` unchanged.
- NOT run: Windows CI (runs on the PR), installer job, a real USB unplug / offline network share on Windows, Windows PC test, icon look in the real Windows taskbar.

## Risks / notes
- "Test backup folders" still probes under the application lock (unchanged, Owner-initiated); an offline network share there can pause the counter for seconds. Status and Back up now no longer touch folders under the lock.
- `only_on_data_disk` still counts a configured but unreachable folder as off-disk; the new not-found warning covers that case.
- A last good backup older than 24 h shows its own warning first; the not-found line then shows on the Test backup folders list.

---

# LAST RUN: Windows PC fixes (11 Dec 2026)

Branch `claude/determined-bohr-sl4ird` (new, from latest) main `ee5ba61`. Five issues found on a real Windows PC; only these were changed.

## Code read first (main `ee5ba61`)
1. Single instance: `src-tauri/src/lib.rs:14-23` `run()` built Tauri at once; `setup` resolved paths (`state.rs:54-68`, `%LOCALAPPDATA%\TREZQORA`), managed `AppState` and started the LAN and backup workers. Nothing stopped a second process.
2. Reset PIN: `src/screens/Tv01.tsx:78` used `window.prompt` (PIN in clear text). Themed `Dialog` at `src/screens/ui.tsx:94-124`, masked `PinBox` at `ui.tsx:149-151`. Server check: `src-tauri/core/src/tv.rs:295-307` (`auth::validate_pin`, `auth.rs:113`, Owner PIN, audit `CASHIER_PIN_RESET`).
3. TD01 focus ring: `src/screens/Td01.tsx:113,116,127,130,139,141` labels `flex flex-col` with no gap; `src/index.css:71` ring is 3px + 2px offset, so it covered the bottom ~4 px of every label in the form ("Generic formula" at `Td01.tsx:124`).
4. TD01 trailing "·": `Td01.tsx:168` detail line and `Td01.tsx:73` search list joined `manufacturer` with a fixed " · ".
5. Login scrollbar: `src/screens/Login.tsx:33` form `mt-[10vh]`; `src/index.css:60` makes html/body/#root 100% high, and the top margin collapsed through `#root` onto `<body>`, adding 10vh of scroll in the desktop build (no DEMO label above the form there).

## What changed
1. New `src-tauri/src/single_instance.rs`: `acquire(dir)` creates the folder, opens `instance.lock`, `File::try_lock()`; `WouldBlock` = second instance, any other error = open normally. Holder writes its pid to `instance.pid`. `focus_existing(pid)` (Windows only) finds the pid's visible unowned top-level window, restores it if minimised and calls `SetForegroundWindow`. `lib.rs` `run()` does this before `tauri::Builder`, and on a second instance returns before the database, `AppState` or any worker. `Cargo.toml`: `[target.'cfg(windows)'.dependencies] windows = 0.62` (Blueprint 1.10 approved crate, already in `Cargo.lock` as a Tauri dependency; the lock gains one edge, no new package). `DECISIONS.md`: one line.
2. `Tv01.tsx`: `ResetPinDialog` in the themed `Dialog`, two fields (New PIN, Repeat), `type=password`, `inputMode=numeric`, `autoComplete=off`, digits only, max 6; both cleared on Cancel, Esc and after Save. New `pinResetProblem` (`src/lib/tv.ts`) only checks "filled and equal"; the 4-6 digit rule, Owner PIN and audit stay in Rust, unchanged. Owner PIN still comes from the existing box at the top.
3. `Td01.tsx` MedicineForm: the six field labels get `gap-1.5`, so the ring clears the label (whole form, so the grid rows stay aligned).
4. New `dotJoin` (`src/lib/td.ts`) skips empty parts; used at `Td01.tsx:73` and `:168`. Text is unchanged when every part is filled.
5. `Login.tsx`: the form sits in a wrapper with `pt-[10vh]` (padding does not collapse); the form's position is unchanged.

## Tests first (each run and seen failing for the expected reason)
- Rust `single_instance::tests::second_start_sees_the_lock_and_the_holder_pid` failed at "the first start must take the lock" (stub returned Unchecked); now passes. `a_lock_problem_never_blocks_the_shop` and `missing_or_garbled_pid_file_gives_no_pid` guard the other paths.
- Vitest: `td.test.ts` dotJoin (failed: not a function), `td01.build.test.ts` (failed: manufacturer joined by hand; labels without gap), `tv.test.ts` pinResetProblem (failed: not a function), `resetPin.build.test.ts` (failed: `window.prompt` present, no dialog). All pass now.

## Browser preview checks (Playwright on `npm run dev`, Chromium)
- TD01 New medicine, Generic formula focused: ring top minus label text bottom was +4.03 px (overlap) at 1366x768, +3.55 at 1920x1080, +4.03 at 1280x720; after: -1.95, -4.88, -1.58, and -0.88 at 1024x768 (clear).
- Login (DEMO label removed to match the desktop build): page scroll height 845 vs window 768 (scrollbar) at 1366x768, same +10vh at 1920x1080, 1280x720, 1024x768; after: equal at all four, form bottom unchanged.
- TD01 medicine saved with empty Company: detail "Paracetamol · TABLET · ROOM_15_25C", list "Paracetamol · TABLET · 1x10" (no trailing dot).
- TV01 Reset PIN: dialog opens, both fields password / numeric / autocomplete off, first focused, letters dropped, mismatch shows "The two PINs do not match", Esc closes, reopening shows both fields empty, Save closes the dialog and calls the backend (preview mock answers "nothing is saved").

## Gates (Linux container, final tree)
- `cargo fmt --check`: 0. `cargo clippy --all-targets -- -D warnings` (workspace; GTK/WebKit dev libraries installed in the container only): 0. `cargo test` (workspace): 0 (app 10 passed; core 268 passed, 8 ignored; r2b0 baseline 8 passed, 4 ignored).
- Windows-only code: `cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings` on a scratch crate holding `single_instance.rs`: 0 (compile/lint only, not run).
- `npm run lint`: 0. `npm test`: 0 (30 files, 139 tests). `npm run build`: 0.
- `pkr_golden.txt`: unchanged (no diff against main).
- NOT run: Windows CI (runs on the PR), installer job, two real starts on Windows, Windows PC test.

## Risks / notes
- Window focus is best effort: Windows can refuse `SetForegroundWindow` and only flash the taskbar button; a second start during the first one's start-up (no window yet) just exits. If two starts race, the second may read a stale `instance.pid`; it then focuses nothing or, very rarely, another program's window. It never opens the database.
- The lock is per Windows user (`%LOCALAPPDATA%`); each Windows user already has a separate data folder.
- `instance.lock` and `instance.pid` stay in `%LOCALAPPDATA%\TREZQORA` after uninstall (like `Data`); the installer smoke check only requires the program files to be gone.
- Not proven here: the Windows-only focus code was compiled and clippy-checked for `x86_64-pc-windows-msvc` in a scratch crate (same file, same `windows` 0.62.2 features) but never run; the PR's Windows CI and a real Windows PC test are still needed.
