# LAST RUN: CI installer smoke check audit (Option A), 14 Dec 2026

Branch `claude/hopeful-volta-uuw20c` from main `cfb0e2f`. Code commit `9d3bdc46f353d60007b5e7817bd4ebc92affe21e`.
Patch `audit/ci-smoke-audit.patch` = origin/main..9d3bdc4 (1 commit), SHA-256 `fcf8d258539581c8ef640c055ebd7ce21bc881f82b88215b68f2b5a2b0fda916`.
Owner decision (14 Dec 2026): (b) Option A; (c) no workflow_dispatch run. Supersedes draft PR #38 (same scope; its CI failed on the Windows runner because its text tests assumed LF line ends; see below).

## Findings (audit of main cfb0e2f)
1. Job token left on disk. `.github/workflows/ci.yml:25,73,97` (before) used `actions/checkout@v4` with the default `persist-credentials: true`, so the token stayed in `.git/config` while `npm ci` and cargo build scripts ran; in the installer job that token has `contents: write`. Fixed: `ci.yml:27,77,104` (after) `persist-credentials: false`.
2. Misleading comment. `ci.yml:93` (before) said "plain main builds only need read" but the job grants write. GitHub job `permissions` cannot depend on the ref, so write stays (tauri-action needs it for the v* draft release; the token is passed to it only on v* tags, `ci.yml:122`). Comment corrected at `ci.yml:97-98` (after). No other permission change.
3. "Data kept on uninstall" was claimed, never checked. `installer-smoke.ps1:138-149` (before) only listed what remained. Fixed: `installer-smoke.ps1:22-25,143-148,156-159,174-177` (after): a synthetic marker is written in `%LOCALAPPDATA%\TREZQORA\Data` and `\Backups` (paths from `src-tauri/src/state.rs:54-68`), the check fails if either marker is gone after uninstall, and the script removes only its own marker (and a folder only if it made it and it is empty).
4. CLAUDE.md status: `CLAUDE.md:41-42` items 3 and 4 marked DONE (C2 built as F5, `DECISIONS.md:168`). DECISIONS.md: one line (`DECISIONS.md:188`).
Not changed (Owner limit, noted only): `${{ steps.tauri.outputs.artifactPaths }}` is pasted into PowerShell text (`ci.yml:134,153`); paths come from our own build, low risk. Actions are not pinned to SHAs (open item).

## Tests
`src/lib/ciSmoke.build.test.ts` (6 checks x LF and CRLF = 12). Red first on main: 8 failed, 4 passed (the 4 already-true permission checks); failures were the missing `persist-credentials: false` and the missing markers, as expected. Green after the fix: 12 passed.
PowerShell: parsed with pwsh 7.4.6 on Linux (0 parse errors); a dry run with a missing installer printed `SMOKE FAIL: installer not found` and exited 1 without touching the data folders. The real install/uninstall path is proven only on Windows when the installer job runs on main.

## Gates on 9d3bdc4 (Linux container)
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (323 passed, 0 failed, 11 ignored); npm run lint 0; npm test 0 (45 files, 198 passed); npm run build 0. pkr_golden.txt unchanged.
NOT run: Windows installer build and smoke run (runs on merge to main), workflow_dispatch (Owner said no), GitHub CI result on this PR (pending at write time).

## Needs the Owner
Review the draft PR, close draft PR #38 as superseded, and approve the merge only when CI is green.
