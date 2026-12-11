# LAST RUN: Windows PC fixes, round 3 (11 Dec 2026)

Branch `claude/funny-hamilton-62qcae`, new from `origin/main` a9719ab. One commit per fix, then this audit commit and the patch commit. The previous run's report is in git history (`git show a9719ab:audit/LAST_RUN.md`).

## Code read first
- Fix 1: `src-tauri/src/single_instance.rs:60-98` (before) chose the first window of the holder PID that was visible with no owner. tao 0.38.0 `src/platform_impl/windows/event_loop.rs:626-687` `create_event_target_window` (crate downloaded from crates.io into scratch and read): class "Tao Thread Event Target", ex style `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW`, no parent/owner, then `SetWindowLongPtrW(GWL_STYLE, WS_VISIBLE | WS_POPUP)`. Confirmed: it matches the old rule. `Cargo.lock` pins tao 0.38.0. `tauri.conf.json:13-22` main window sets no skipTaskbar/focusable, so it has neither style.
- Fix 2: `src-tauri/src/state.rs:75-76` probed in `ensure_boot`; `core/src/app.rs:472` `open_app` probed again. `SystemProbe` `core/src/machine.rs:121-126`. Other probes left as they are: `commands.rs:138` (setup), `:422` (rehost), `tv_cmd.rs:245,270,293,312` (restore), `:526` (LAN join).
- Fix 3: `src/screens/ui.tsx:53-58` AlertBar = `<b>label</b><span>·</span><span>text</span>` in `.tz-alert` (`src/index.css:109`, `display:flex; flex-wrap:wrap`). A long text item cannot shrink, so it wraps as a whole under "Backup ·". TV09 use: `src/screens/Settings.tsx:69`.

## What changed
1. `single_instance.rs`: pure `is_main_window(visible, has_owner, ex_style)` = visible, no owner, and neither `WS_EX_TOOLWINDOW` nor `WS_EX_NOACTIVATE`; local constants checked equal to the `windows` crate constants at compile time on Windows; `focus_existing` reads `GWL_EXSTYLE` with `GetWindowLongW` (works on 32- and 64-bit). No new crate or feature.
2. `state.rs`: `ensure_boot` calls `ensure_boot_with(g, &SystemProbe)`; it probes once, stores `g.machine` as before, and passes `FixedProbe(parts)` to `open_app`. Memory only. `machine.rs`: doc comment of `FixedProbe` only.
3. `ui.tsx`: AlertBar text span gets `tz-alert-text`; `index.css`: `.tz-alert-text { flex: 1 1 0%; min-width: 0; overflow-wrap: anywhere; }`. Other direct `.tz-alert` users (ErrorBoundary, Ti01, Tm01, Tx01, Td01, Tv01, Wizard) unchanged.
4. `DECISIONS.md`: one line.

## Tests first (seen failing for the expected reason, then passing)
- `single_instance::tests::only_the_real_main_window_is_brought_forward`: with the old rule it failed on "the tao event-target window must be skipped".
- `state::tests::one_boot_probes_the_hardware_exactly_once`: failed `left: 2, right: 1`; now 1, and a repeat `ensure_boot` in the same boot adds no probe. `a_computer_not_set_up_probes_once_too` guards the not-set-up path. These use dummy files, so the boot ends Failed after the probe; a full successful boot cannot be built in the app crate without signing a licence, which needs the vendor-only feature (not enabled). The successful `open_app` path with a fixed probe is already covered by the core tests.
- `src/lib/alertbar.build.test.ts` (new): failed (no `.tz-alert-text` markup / rule), now passes. Honest limit: vitest runs in node with no layout engine, so it is a structural test only.
- Layout measured once in Chromium (Playwright, scratch script, not in CI), 600 px wide, real `.tz-alert` CSS: before, long text started at y 42 under the label (y 19); after, text at x 100 beside "Backup ·", 3 lines, no overflow; short text position unchanged.

## Gates (final code, Linux container)
- `cargo fmt --all --check` 0; `cargo clippy --workspace --all-targets -- -D warnings` 0 (first run failed: Windows-only helpers unused on Linux; fixed with `cfg(any(windows, test))`, all gates rerun); `cargo test --workspace` 0 (app 13, core 270 + 8 ignored, r2b0 8 + 4 ignored); `npm test` 0 (33 files, 155 tests); `npm run lint` 0; `npm run build` 0.
- Windows-only code: `cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings` and `--lib` on a scratch crate holding `single_instance.rs` with windows 0.62.2: 0 (compile/lint only, not run).
- `pkr_golden.txt`: not in the diff.

## NOT run
- Windows CI (runs on the PR), installer job, any run on real Windows: the second-start focus, minimized-window restore, the start-up time saved by one probe, and the TV09 banner look on the shop PC are NOT proven.
- `SetForegroundWindow` can still be refused by Windows (taskbar flash instead); unchanged.

## Patch
- `audit/windows-pc-fixes-3.patch` = `git format-patch --stdout a9719ab..d15d03522896b8dea2e63f1886523c2686c93530` (4 commits). SHA-256 `25dae23ba46d923d99032ff42efe92476b36a61e116665fa1c1a5d593632af78`.
