# LAST RUN: CI installer smoke check audit (Option A), 12 Dec 2026

Branch `claude/ci-smoke-audit-1797063434` from `origin/main` cfb0e2f (clean tree). Draft PR, not merged. No `workflow_dispatch` run was started (Owner decision c). Patch and SHA-256: end of this file.

## Audit of the existing smoke check (main cfb0e2f)
- Last main run 48835748351 (11 Dec 2026): installer job passed; self-test MissingApp and ExitEarly failed as expected; real run: installed, app running after 30 s (window "TREZQORA"), closed, uninstalled, program files and registry entry gone.
- The same log shows `persist-credentials: true` on checkout: the job token stayed in `.git/config` for every later step (in the installer job that token has `contents: write`).
- The script printed "remaining (kept by design)" but listed nothing, and never checked that the shop data folder survives uninstall: an uninstaller that deleted `%LOCALAPPDATA%\TREZQORA\Data` would still have passed. DECISIONS (CI installer smoke check line) claims the data is kept; that was not proven.
- Checked and fine: binary name, install folder lookup, self-test expectations, cleanup in `finally`, release token only on `v*` tags, `default-members` makes `cargo test` cover the core crate.

## Changes
| Item | BEFORE (cfb0e2f) | AFTER | Test | RED | GREEN | Commit |
|---|---|---|---|---|---|---|
| Token left in git config | .github/workflows/ci.yml:25, :73, :97 (checkout, default persist-credentials true) | ci.yml:27, :77, :103 `persist-credentials: false` | src/lib/ciSmoke.build.test.ts "never leaves the job token in the git config of a checkout" | failed: checkout `v4` not followed by `with: persist-credentials: false` | passed | e1aa3ee |
| Permissions | top-level `contents: read`; installer `contents: write` (ci.yml:95) | unchanged; write kept only in installer (ci.yml:99), needed by tauri-action to upload the draft release on `v*` tags | "is read-only by default", "raises contents to write only in the installer job" | passed first run (already correct; guards against regression) | passed | e1aa3ee |
| Data kept on uninstall not checked | .github/scripts/installer-smoke.ps1:138-149 | installer-smoke.ps1:22-24 (`$DataDir`, `$DataMarker`), :142-146 marker written, :154 fail if gone, :169-171 marker removed in `finally` | "puts a marker in the shop data folder before uninstalling", "fails when uninstall removed the shop data folder" | 2 failed: no `$DataMarker` in the script | passed | e1aa3ee |
| Status lines | CLAUDE.md:41-42 (items 3 and 4 open) | CLAUDE.md:41-42 DONE | - | - | - | bba95a8 |

DECISIONS.md: one line (CI smoke audit), commit bba95a8.

## Gates on bba95a8
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (app 14, core 300 passed, 8 ignored pre-existing; r2b0_pkr_baseline 9 passed, 3 ignored pre-existing); npm run lint 0; npm test 0 (45 files, 191 tests); npm run build 0. ci.yml parsed with a YAML parser: three checkouts with `persist-credentials: false`, `contents: write` only on the installer job. pkr_golden.txt unchanged.

## NOT run
- The PowerShell script was not executed (no Windows here, no PowerShell installed); the new marker check is proven only when the installer job runs on main after merge. The tests above read the files as text.
- No self-test case proves the new data check fails on a fault: that needs one more line in the ci.yml self-test list, which this PR may not change (Owner limit).
- GitHub CI: at the last attempt (PR #37) jobs were not started because of the account's billing / spending limit.

## Risks
- If the Tauri uninstaller does delete the data folder, main CI turns red after merge: that would be a real data-loss defect, found before launch.
- The installer job still gets `contents: write` on main builds and on a manual run of any branch (job permissions cannot depend on the ref without splitting the job, which this PR may not do); with `persist-credentials: false` the token is no longer written to disk.

## Patch
`audit/ci-smoke-audit.patch` = commits e1aa3ee..1e28364 (3 commits on cfb0e2f), SHA-256 `aba54b242d2f056941f28f2604888c94cd0d6c376730e98a8f275a34e834af9d`. The commit adding the patch and this section is not inside it.
