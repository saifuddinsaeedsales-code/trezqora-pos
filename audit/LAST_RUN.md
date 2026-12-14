# LAST RUN: Batch B item 2, EA-38 (amber shell banner), 14 Dec 2026

Branch `claude/ea38-shell-banner` from main `1c2d842` (PR #40 merged by the Owner). Code commit `01b787a42f44fa1246233c9793fcf7771b149bdd`. Draft PR, not merged.
Patch `audit/ea38-shell-banner.patch` = origin/main..01b787a (1 commit, 4 files), SHA-256 `87c157b4633241603f442b99ca3da6b120aa354abf19f928320307cd51ec6f5a` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) `FINDINGS_REGISTER.md` EA-38 ("old amber `bg-warn` on the shell banner", `src/screens/Shell.tsx:95`).

## Evidence

| Finding | File:line before | File:line after | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-38 | `src/screens/Shell.tsx:71-78` (banner text), `:95` (`bg-warn ... text-warn-ink`) | `src/screens/Shell.tsx:72`, `:89`; `src/lib/shellBanner.ts` | `src/lib/shellBanner.build.test.ts` (4 behaviour checks + 2 source checks x LF and CRLF = 8) | First run: `Cannot find module './shellBanner'`. With the helper added and Shell.tsx still as on main: 4 failed, 4 passed: `expected 'import { useEffect, useState } from "…' not to match /\b(bg|text|border)-warn/` and `... to contain 'shellBanner(status)'` (LF and CRLF). | 8 passed |

Colours after: posting blocked = `bg-danger text-white` (Capsule red #a3121f); clock warning or licence expiring = `border-b-2 border-primary bg-nav text-on-nav` (Deep Navy #0b1f3a, Mint #3ddc97 rule), the same classes `BackupBanner.tsx:29` already uses. No new token, no icon.
Unchanged: banner text (tested word for word), the "Warning:" label, `role="alert"`, when the banner shows.
Not changed (outside this item, noted for the Owner): the amber `warn` token still used on base screens: `Ti01.tsx:55,75` (low-stock and 60-day bands), `Tv01.tsx:173`, `Tp01.tsx:34`, `.tz-pill-warn`, `.tz-alert-warn` (`index.css:105,115`). Moving lists to `DataTable` (other half of EA-38) not done.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- The source check is text-based; there is no rendered DOM test (a DOM test library would be a new dev dependency). The behaviour of the text and tone is tested through the pure `shellBanner` function the Shell now calls.
- Contrast: white on #a3121f and white on #0b1f3a are both well above 4.5:1. Tailwind classes already exist in the build (used by BackupBanner).
- When the shell reminder and the backup reminder show together, two Navy bars stack; each starts with its own label word.

## Gates on 01b787a (Linux container)
npm run lint 0; npm test 0 (50 files, 222 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), a screenshot of the running app, Windows build.

## Needs the Owner
Look at the colours (red for blocked posting, Navy + Mint for reminders), decide later whether the remaining amber on base screens should also go, and merge only when CI is green.

# LAST RUN: Batch B item 1, EA-15 (CI cargo audit exceptions), 14 Dec 2026

Branch `claude/ea15-cargo-audit` from main `63a06bfdeb02fa36f30f7c4dfe4192072f3e8e30`. Code commit `eb9399fb3c6539807f34968716896bab5fafeed3`. Draft PR, not merged.
Patch `audit/ea15-cargo-audit.patch` = origin/main..eb9399f (1 commit, 3 files), SHA-256 `82f04e1876f87b14355b3af1c68a0939df0e9b0311cc760c6a451688afd2e852` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) `FINDINGS_REGISTER.md` EA-15, roadmap row 3.

## Evidence

| Finding | File:line | Test | RED (main) | GREEN (branch) |
|---|---|---|---|---|
| EA-15 | `.github/workflows/ci.yml:86` | `src/lib/cargoAudit.build.test.ts` (4 checks x LF and CRLF = 8) | 6 failed, 2 passed: `expected [ 'RUSTSEC-2026-0620', …(1) ] to not include 'RUSTSEC-2026-0620'`; `expected [ 'RUSTSEC-2026-0620', …(1) ] to deeply equal []`; DECISIONS check `expected false to be true` (no EA-15 line). The 2 passes were "still runs cargo audit on Cargo.lock" (already true). | 8 passed |

Exception list, before (`ci.yml:86`): `--ignore RUSTSEC-2026-0620 --ignore RUSTSEC-2026-0543`. After: none (`cargo audit --file src-tauri/Cargo.lock`).
Why safe: cargo-audit 0.23.0 (installed in a scratch folder, the same `cargo install cargo-audit --locked` CI uses), advisory DB 1641 advisories, 14 Dec 2026, 495 crates:
- with both ignores: exit 0, 0 vulnerabilities, 3 allowed warnings;
- with no ignore: exit 0, 0 vulnerabilities, 4 allowed warnings. RUSTSEC-2026-0620 does not appear (only `curve25519-dalek 5.1.0` in `Cargo.lock`). RUSTSEC-2026-0543 = `chrono 0.4.45` unmaintained, "No fixed upgrade is available", warning only.
- Other warnings seen (not changed, no bump allowed): `serde`, `serde_core`, `serde_derive` 1.0.229 marked yanked.
Files: `.github/workflows/ci.yml` (1 line), `DECISIONS.md` (1 line appended), `src/lib/cargoAudit.build.test.ts` (new). No dependency added or bumped; `Cargo.lock`, `package-lock.json` unchanged.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- The audit step still fails on any real vulnerability (default cargo audit behaviour); only the hiding of advisories was removed.
- The test reads the files as text; it cannot prove the GitHub job result. The "no exception" check fails if anyone adds an `--ignore`, so a new exception needs a deliberate test + DECISIONS change.
- Not done (outside this item): pinning actions to SHAs (open item, needs the Owner); `--deny warnings` not added (would fail CI on the unfixable chrono warning).

## Gates on eb9399f (Linux container)
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored, pre-existing); npm run lint 0; npm test 0 (49 files, 214 passed); npm run build 0.
Note: the first clippy/test run failed (exit 101) only because this container lacked the GTK/WebKit system libraries; they were installed with apt (system packages, not project dependencies) and every gate was rerun.
NOT run: GitHub CI on this PR (pending at write time), the CI "Dependency audit" job itself, Windows build, installer smoke.

## Needs the Owner
Approve EA-15 (no security exception; chrono warning stays visible), review the draft PR, and merge only when CI is green.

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

## Update: main merged in (14 Dec 2026)
PR #37 was merged into main (`d706af1`); main was merged into this branch (merge commit `fee988e3a43aefb6b6ff60922e07c8d625cf43ea`, no rebase, no force-push). Conflicts in `DECISIONS.md` and this file were resolved by keeping both sides (no line of either deleted; checked line by line); no code changed in the merge. The SHA-256 above is superseded.
Patch now = `git diff origin/main..fee988e` without the two audit files (5 files, +101 -5; `git apply --check` on main `d706af1` ok): `audit/ci-smoke-audit.patch`, SHA-256 `2ee1445f1d37168150ec89f6fcecabd70515a26b836e6c90af1293cc2a12b063`.
Gates on fee988e (Linux container): cargo fmt 0; cargo clippy --workspace --all-targets -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored); npm ci 0; npm run lint 0; npm test 0 (48 files, 206 passed); npm run build 0. testdata (pkr_golden.txt) identical to main.
NOT run: Windows installer smoke run (runs on merge to main), workflow_dispatch (Owner said no), GitHub CI on this push (pending at write time).

# LAST RUN: enterprise-audit fixes (no-decision findings), 12 Dec 2026

Branch `claude/modest-tesla-m8o6n8`, created from `origin/main` cfb0e2f599c40ceb3cc3a281098ca1e79f6c292f (clean tree). Draft PR, not merged. `claude/enterprise-audit` was only read (`audit/enterprise/FINDINGS_REGISTER.md`). Patch and SHA-256: see the end of this file.
Every finding was re-checked on main before the change. RED = the new test run on the unfixed code; GREEN = the same test after the fix. "Compile error" means the API the test needs did not exist on main (the defect was the missing behaviour).

## Findings

| ID | Status | BEFORE (main) | AFTER (branch) | Test(s) | RED (expected reason) | GREEN | Commit |
|---|---|---|---|---|---|---|---|
| EA-05 | fixed | core/src/keyring.rs:170, core/src/backup.rs:109 (write + rename, no fsync, no .bak) | core/src/util.rs:36 `write_durable`, core/src/keyring.rs:30 `bak_path` | tests_ea05_durable (4) | 4 failed: fsync list empty for anchor, keyring, backup; damaged keyring.json gave a JSON EOF error (no .bak fallback) | 4 passed | eb87cbb |
| EA-03 | fixed | src/commands.rs:280 (chain_health under the app lock) | src/commands.rs:279, core/src/verifier.rs:332 `VerifyJob::chain_health` | tests_ea03_chain_health (2) | compile error E0599: no off-lock chain check | 2 passed (runs while a writer holds BEGIN IMMEDIATE) | 4605042 |
| EA-04 | fixed | src/commands.rs:40 (poisoned lock = permanent "state is unavailable") | src/state.rs:43 `AppState::lock`, core/src/db.rs:90 `recover_after_panic` | tests_ea04_poison; app state `a_poisoned_state_lock_is_recovered_by_the_next_caller` | compile errors E0425/E0599: no recovery existed | passed | 59a50d4 |
| EA-19 | fixed | core/src/migrations.rs:90 (`run` ignored unknown versions) | core/src/migrations.rs:109 `check_not_newer`, core/src/restore.rs:156 schema check | tests_ea19_newer_db (2) | `run` returned Ok([]) for schema 9.9.9; backup check passed with no schema check | 2 passed | 2119d13 |
| EA-36 | fixed | src/state.rs:15 (missing keyring = NotSetup = Wizard) | core/src/app.rs:53 `interrupted_restore`, src/state.rs:110 | tests_ea36_interrupted_restore (2); app `an_interrupted_restore_is_not_shown_as_a_new_computer` | app test got NotSetup; core compile error E0425 | passed | c1291af |
| EA-07 | fixed | core/src/pos.rs:622 (no idempotency) | core/src/pos.rs:637, migration 0010 (5.2.9) `sale_post_requests` | tests_ea07_idempotency (3, incl. upgrade of a database with data) | second post with the same id created INV-000002 | 3 passed | b1bfc32 |
| EA-22 | fixed | src/screens/Ts01.tsx:217 (`.catch(() => undefined)`, line removed anyway) | src/lib/ts.ts:92 `cancelLogged`, src/screens/Ts01.tsx | src/lib/lineCancel.test.ts (2) | TypeError: cancelLogged is not a function | 2 passed | 04b5540 |
| EA-30 | fixed | core/src/restore.rs:637, src/screens/Recovery.tsx:123 | core/src/restore.rs:644 WARNING text, src/screens/Recovery.tsx:130 tick | tests_ea30_prelogin_restore; restoreWarning.build.test.ts (2) | plain note without WARNING; vitest 2 failed (no warning, no tick) | passed | 8793efe |
| EA-35 | fixed | core/src/grn.rs:418 (no MRP sanity check) | core/src/grn.rs:431 `mrp_check`, src/screens/Tm01.tsx:92 `MrpWarnings` | tests_ea35_mrp_warning (2) | compile errors E0432/E0425 | 2 passed | 1f734fa |
| EA-29, EA-39 | fixed | core/src/verifier.rs:14 (only CHAIN, STOCK, PARTY_BALANCE) | core/src/verifier.rs:168 `control_totals` (TOTALS A2, MOVEMENTS A4, SHIFT A6, GRN A7, LINKS) | tests_reconcile ea29_* (5), ea39_* (1) | 5 tamper tests failed (no new kinds); clean-data test passed | 6 passed; first fix false-positived a full return with rounding (tests_seed), rule corrected | 4765512 |
| EA-18 | fixed | core/src/anchor.rs:87, core/src/receipt.rs:34 (MACs compared with !=) | core/src/crypto.rs:11 `ct_eq`, also core/src/chain.rs:580 | tests_ea18_ct_eq (2) | compile error E0432 | 2 passed | a2c553a |
| EA-06 | fixed | core/src/backup.rs:39 (container built in memory) | core/src/backup.rs:65 `copy_chunked`, :169 `write_verified` | tests_ea06_stream | largest buffer 4,341,921 bytes = whole 4,341,760-byte database (seam added first, no behaviour change) | peak under 1 MiB, two identical verified files | 502540b |
| EA-20 | fixed | migration headers only had rollback notes in comments | core/src/migrations.rs:170 `rollback_last`, core/migrations/down/0005..0010 | tests_ea20_rollback (2) | compile error E0425 | 2 passed (shape equals reference, data kept, re-apply works; refused with an open draft) | 8a90b36 |
| EA-17 | fixed (coverage) | src/commands.rs:433 `td_ctx` untested; no check that each command is guarded | src/tests_ea17_perm.rs (6) | same | no ungated command exists on main, so the tests passed first run; mutation RED: a temporary unguarded, unregistered command failed 2 tests ("no session check", "not registered"), then removed | 6 passed | b8a4fc6 |
| EA-37 | fixed | src/lib/mock.ts:28 (rounding gave -0), mock postSale had no request-id check | src/lib/mock.ts:188 `requestIdError`, :942 `PARITY`; core/testdata/mock_parity.json | tests_ea37_parity (4, Rust); mock.parity.build.test.ts (4) | vitest 2 failed: `expected -0 to be +0`; `"short": expected null to be 'the bill request id is not valid…'` | Rust 4 passed, vitest 4 passed | df1e274 |

Decision lines: DECISIONS.md (commit 0a866f7). Existing migration-list tests were extended with "5.2.9" (no assertion removed). pkr_golden.txt SHA-256 955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0, unchanged.

## Gates on 0a866f7 (code), rerun after this file
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (core 332 passed, 8 ignored pre-existing; app 22 passed; r2b0_pkr_baseline 9 passed, 3 ignored pre-existing); npm run lint 0; npm test 0 (47 files, 194 tests); npm run build 0.

## NOT run or NOT testable here (Linux container)
- Windows: fsync/rename durability (Windows rename has no write-through flag without unsafe code), Windows build and installer, the desktop UI walk-through (F8 error, restore tick, MRP warning bar).
- Full-scale perf run (`TZ_PERF_FULL=1`): verifier with the new control totals not re-timed at 100k bills.
- GitHub CI result: pending at write time.

## Limits and risks
- EA-06 covers writing the backup; restore still reads the whole backup into memory.
- EA-20 `rollback_last` is a tested core function only; no screen or command calls it; migrations 5.2.0 to 5.2.3 are refused (would destroy data).
- EA-17 guard check is a source-text check (td_ctx / require_user / require_owner), not a type-level proof; 13 pre-login commands are listed with reasons.
- EA-35 threshold 20 % is a new constant (DECISIONS); EA-07 request id length is bytes in Rust and UTF-16 units in the mock (same for the UUIDs the screen sends).

## Patch
`audit/enterprise-fixes.patch` = commits eb87cbb..11ee29d (17 commits on cfb0e2f), SHA-256 `eb2a0daa2379229f4957cdb8dc1578c801189cac9c1139cf1d7fe89e7187f2ec`. The commit that adds the patch and this section is not inside the patch.
