# LAST RUN: CI installer smoke check + Pakistan-only roadmap (11 Dec 2026)

Branch `claude/affectionate-darwin-smhw51` (from main 38bfcc6), draft PR #29. No app code changed.

## What changed
- `.github/scripts/installer-smoke.ps1` (new): silent install (`/S`), app `trezqora-app.exe` + `uninstall.exe` + uninstall registry entry present, start app, still running after 30 s, close, silent uninstall, binary/uninstaller/registry entry gone. Failures print `SMOKE FAIL: ...` and exit 1; an early exit prints the app's stdout/stderr, files in the install folder and Application-log errors. `-Fault MissingApp|ExitEarly` is for the CI self-test only.
- `.github/workflows/ci.yml` installer job: runs on `workflow_dispatch` of any branch (pull requests still skip it); `GITHUB_TOKEN` and tag/release name reach tauri-action only on `v*` tags; three new steps after the artifact upload (find installer, self-test, real check).
- `CLAUDE.md`, `DECISIONS.md`: Owner decision 11 Dec 2026 (Pakistan only; R2-B removed, PR #28 to be closed unmerged; R2-C and R3 after launch, R3 undefined in repo; C2, vendor PUBLIC key + keygen compatibility, FBR decision before launch) and the smoke-check decision line.

## CI runs (2 manual runs used of 3)
- Run 1 https://github.com/saifuddinsaeedsales-code/trezqora-pos/actions/runs/48728882338 : FAILED (expected learning). The installed binary is `trezqora-app.exe`, not `TREZQORA.exe`, so the MissingApp self-test failed for the wrong reason, and the self-test step inherited the child's deliberate exit 1. Both fixed.
- Run 2 https://github.com/saifuddinsaeedsales-code/trezqora-pos/actions/runs/48731517007 : SUCCESS. Self-test: MissingApp -> "app not found" (exit 1), ExitEarly -> "app exited early" with the stand-in's output printed (exit 1). Real check: installed, app running after 30 s (window "TREZQORA"), closed, uninstalled, PASS. tauri-action logged "No releaseId or tagName provided, skipping all uploads"; the repo has 0 releases.
- PR runs (pull_request): https://github.com/saifuddinsaeedsales-code/trezqora-pos/actions/runs/48731525616 success; installer job skipped as intended.

## Local gates (Linux container)
- `cargo fmt --all -- --check`: 0. `npm test`: 0.
- `cargo clippy --all-targets -- -D warnings` and `cargo test` for the whole workspace: NOT run locally (the Tauri shell needs GTK system libraries not present here); run for `-p trezqora-core`: clippy 0, test 0 (270 passed, 0 failed, 12 ignored). Full workspace gates ran on Windows in CI (Verify job: success in runs above).
- PowerShell parse check of the script and the inline workflow blocks (pwsh 7.4.6 in scratch, not in repo): 0 errors.

## NOT proven by the smoke check
Licence setup/activation, printing, LAN pairing/sync, backup/restore, upgrade over an older version, a real user's PC (UAC, antivirus, SmartScreen on an unsigned installer, older Windows versions). The runner already has WebView2.

## Risks / notes
- Shop data folder `%LOCALAPPDATA%\TREZQORA\Data` is inside the default install folder; the uninstaller keeps it (not deleted). Untouched here.
- `docs/ENTITLEMENT_CONTRACT.md:33` still mentions R2-B / R2-C; left unchanged (no unrelated edits).
- Actions are still pinned by tag, not SHA (existing open item).
