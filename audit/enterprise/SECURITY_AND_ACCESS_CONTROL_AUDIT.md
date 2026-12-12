# Security and Access Control Audit

Audit base: `main` at `cfb0e2f` (11 Dec 2026). Independent, read-only audit. No source code was changed.
Status words: **Confirmed** = read in code and/or proven by a test I ran; **Partially verified** = read in code, effect not reproduced; **Unverified** = could not be checked here.
Ratings: PASS / PARTIAL / FAIL / UNVERIFIED. Severity: CRITICAL / HIGH / MEDIUM / LOW.
Finding IDs (`EA-xx`) match `FINDINGS_REGISTER.md`.

## 1. Summary table

| Area | Rating | Severity of worst gap | One-line reason |
|---|---|---|---|
| Role-based access control | PASS | LOW | Two roles (OWNER, CASHIER) plus 8 named cashier rights, checked in Rust on every business command. |
| Permission enforcement at backend | PASS | LOW | 134 Tauri commands; every business command reads the session in Rust before any work. |
| Authentication and session | PARTIAL | LOW | argon2id PINs, per-user lockout, Rust-side lock; 4-digit cashier PINs and a 60-minute cap allow slow guessing. |
| PIN and approval security | PASS | LOW | Owner-PIN approvals run in their own step; failed attempts persist; every approval is audit-logged. |
| Separation of duties | PARTIAL | MEDIUM | Cashier self-approval paths closed (M1, F1-F4); but the Owner self-approves everything and there is no third role. |
| Privileged action controls | PASS | LOW | Restore, write-off, count approval, PO approval, settings: Owner + PIN, audit-logged. |
| Encryption at rest | PARTIAL | HIGH | SQLCipher AES-256 is real, but the daily key is derived from hardware IDs that any local user can read, and the key file sits beside the database. |
| Sensitive data protection | PARTIAL | HIGH | Patient name, CNIC/phone, doctor are stored for controlled drugs; protection depends on the key custody above. |
| Audit log protection | PASS (tamper-evident) | LOW | `audit_log` is hash-chained, trigger-protected and anchored; honest limit: someone with the key and SQL can rewrite chain and heads together. |
| Tauri / IPC hardening | PASS | LOW | Strict CSP, `core:default` capability only, no shell/fs plugins, `#![forbid(unsafe_code)]` in core. |
| LAN security | PASS (code) / UNVERIFIED (two PCs) | LOW | SPAKE2 pairing, AES-GCM + HMAC per request, 60 s skew, nonce replay, origin check. Not run on two real PCs. |
| Supply chain | PARTIAL | MEDIUM | `npm audit` 0 high; one undocumented `cargo audit` exception in CI; CI actions not pinned to SHAs; one pre-release crypto crate. |

## 2. Role-based access control (PASS)

- **Fact.** The schema allows exactly two roles: `role TEXT NOT NULL CHECK (role IN ('OWNER', 'CASHIER'))` (`schema.sql:76`). Rust maps them in `core/src/auth.rs:50-58`.
- **Fact.** Cashier rights are eight flags in `permissions_json` (`pos_sale`, `pos_return`, `tm_grn`, `tm_supplier_return`, `tp_create_po`, `ti_view_stock`, `tf_khata_recovery`, `tx_view_sales`; Blueprint TV01). The checks are `perms::owner`, `perms::has`, `perms::write`, `perms::write_in`, `perms::owner_write_in` (`core/src/perms.rs:7-52`). The Owner passes every check.
- **Fact.** `Session::reload` re-reads role and rights after a permission edit or LAN sync, and signs out a deactivated user (`core/src/session.rs:46-56`; called from `src-tauri/src/tv_cmd.rs:23-27` and `src-tauri/src/lan_net.rs:530`).
- **Assessment.** Correct and simple. It fits a one-owner pharmacy. It has no "manager" or "pharmacist" role, so duties cannot be split above cashier level (see section 6).

## 3. Permission enforcement at the backend (PASS)

- **Method.** I listed all `#[tauri::command]` functions (97 in `commands.rs`, 29 in `tv_cmd.rs`, 8 in `settings_cmd.rs` = 134) and checked which ones do not start with `session.require_user()`, `session.require_owner()` or the helper `td_ctx` (`src-tauri/src/commands.rs:433-437`, which calls `require_user`).
- **Result.** Only 13 commands have no session check, and each is a pre-login path by design: `app_status`, `run_wizard`, `login`, `logout`, `lock_session`, `unlock_session`, `recovery_challenge`, `reset_owner_pin`, `unlock_clock`, `rehost_installation`, `restore_from_backup`, `lan_discover`, `join_shop`.
  - `run_wizard` and `join_shop` refuse unless the PC is not set up (`commands.rs:135-137`, `tv_cmd.rs:486-488`).
  - `restore_from_backup` refuses when the app is running (`tv_cmd.rs:307-309`) and needs the 128-bit recovery code. When the live database cannot be opened, the M3 "would lose posted records" comparison is skipped by design (DECISIONS line 157). Finding **EA-30** (LOW).
  - `reset_owner_pin`, `unlock_clock`, `rehost_installation` need a vendor-signed token (Blueprint 1.6).
- **Then the core re-checks.** Example: `pos::post_sale` calls `require_pos`, `ensure_module`, `ensure_posting_allowed`, `ensure_tax_mode_consistent`, then `db::posting` (`core/src/pos.rs:622-628`). A source-scan test fails if a posting path bypasses the guard (DECISIONS line 144; test `b1_no_posting_path_bypasses_the_guard`, passed in my run).
- **Limit of this check.** It is a text scan plus reading. I could not run the Tauri IPC layer (see section 12). The core tests that call the same functions passed.

## 4. Authentication and session management (PARTIAL, LOW)

- **Fact.** PINs are argon2id with a random salt (`core/src/auth.rs:130-140`, `Argon2::default()`, which is the OWASP-minimum parameter set).
- **Fact.** PIN policy: Owner 6-12 digits, Cashier 4-6 digits, digits only (`auth.rs:115-127`).
- **Fact.** Lockout: 5 failures (`MAX_FAILURES`, `auth.rs:13`) lock that user for 1, 5, 15, then 60 minutes (`lock_minutes`, `auth.rs:143`), with a `_USER_LOCKED` audit row (`auth.rs:231-245`). Locking the Owner does not stop cashiers.
- **Fact.** The session lives in Rust memory (`core/src/session.rs:8-12`). A locked session refuses every command (`session.rs:58-64`). The UI auto-locks after 5 idle minutes (DECISIONS line 187); Rust has no idle timer of its own.
- **Risk (EA-33, LOW).** A 4-digit cashier PIN has 10,000 values. With the cap at 60 minutes, an insider at the counter can try 5 PINs per hour without end. Each lock writes an audit row, but nothing alerts the Owner.
  - **Business impact.** A colleague could, over weeks, learn another cashier's PIN and post in their name.
  - **Correction.** Raise the cashier minimum to 6 digits for new PINs, or show the Owner a "repeated lockouts" alert on TX01. Owner decision (it changes the Blueprint 1.6 PIN rule).

## 5. PIN and approval security (PASS)

- **Fact.** `approve_with_owner_pin` runs the PIN check in its own step, so failed attempts and the lockout survive even when the posting rolls back (`core/src/auth.rs:296-313`; DECISIONS lines 18, 155, 171, 176, 177).
- **Fact.** Approvals write `OWNER_APPROVAL` audit rows with an action name (examples: `CASH_EXPENSE`, `URGENT_PO`, `CUSTOMER_RETURN_OWN_CASH`, `SUPPLIER_RETURN`, `RESTORE_REQUESTED`, `RESTORE_ROLLBACK`).
- **Previous gaps now closed (verified against current code).**
  - M1 cash expense needs the Owner PIN for a non-Owner and is capped at drawer cash: `tests_m1_expense.rs` passed.
  - F1 own-invoice cash refund needs the Owner PIN: `tests_f1_self_return.rs` passed.
  - F2 urgent receive by a non-Owner needs the Owner PIN: `tests_f2_urgent.rs` passed.
  - F3 reprint scope: `tests_f3_reprint.rs` passed.
  - F4 supplier return above Rs 5,000 needs the Owner PIN: `tests_f4_supplier_return.rs` passed.

## 6. Separation of duties (PARTIAL, MEDIUM)

- **Fact.** Every cashier self-approval path found by the 10 Dec gap report is closed in code (section 5).
- **Fact.** The Owner approves their own actions: a write-off, a cycle-count adjustment, a credit limit, a restore that removes posted records (`accept_rollback`, DECISIONS line 157) all need only the Owner and the Owner PIN. There is no second approver and no role between Owner and Cashier.
- **Assessment (EA-21, MEDIUM).** For an owner-run shop this is normal and accepted. Against SAP-style segregation of duties (requester, approver and poster are different people) it is PARTIAL. The hash chain, audit log and off-system anchors make the Owner's actions *visible*; they do not *prevent* them.
  - **Business impact.** If the business later has an absentee owner and a hired manager, the manager must be given the Owner PIN, and then every control above collapses into one person.
  - **Correction.** Before any multi-staff customer: add a "Manager" role or a second-approver option for write-off, restore-with-rollback and credit limit. Owner decision; this is new scope.
- **Related operating rule.** Two people can have open shifts on the same counter at the same time (EA-08, see `FINANCIAL_AND_INVENTORY_CONTROLS_AUDIT.md`), which weakens the blind closing as a duty-separation control.

## 7. Privileged action controls (PASS)

| Action | Rust control (file:line) | Audit |
|---|---|---|
| Restore from TV01 | Owner role, Owner PIN, recovery code, SHA-256, integrity, verifier, anchor, M3 rollback comparison (`src-tauri/src/tv_cmd.rs:251-275`; `core/src/restore.rs`) | `OWNER_APPROVAL RESTORE_REQUESTED`, `RESTORE_ROLLBACK` |
| Write-off | Owner + PIN, reason required (DECISIONS line 45) | `STOCK_WRITEOFF` |
| Cycle-count approval | Owner + PIN (DECISIONS line 70) | yes |
| PO approval | Owner + PIN (DECISIONS line 37) | `PO_APPROVE` |
| Settings, timezone, profile, supplier-return limit | Owner + PIN, primary counter (DECISIONS lines 109, 138, 143, 177) | yes |
| LAN listen on the network, pairing | Owner + PIN (DECISIONS lines 77-78) | yes |
| Clock unlock, Owner PIN reset, rehost | vendor-signed token bound to a challenge nonce (Blueprint 1.6) | yes |

## 8. Encryption at rest and key custody (PARTIAL, HIGH)

- **Fact.** The database is SQLCipher (AES-256) with a random 32-byte master key (`core/src/db.rs:11-19`; `core/src/keyring.rs:76-80`).
- **Fact.** For daily use the master key is wrapped with a key derived only from hardware identifiers: `hw_key = HKDF(part_a || part_b, salt, "TREZQORA_HW_WRAP_V1|..")` (`core/src/keyring.rs:64-68`). The parts are motherboard UUID, CPU ID and disk serial. The salt and the wraps are in the keyring JSON file in the same Data folder (`keyring.rs:168-176`; `core/src/app.rs:493-498`).
- **Fact.** The project already says this openly: "the database key is locked to this PC's hardware identity (an identifier, not a secret)" (DECISIONS line 141).
- **Fact.** The repository is public (GitHub API `private: false`, checked 11 Dec 2026), so the key-derivation method is public too.
- **Risk (EA-01, HIGH).** Anyone who takes the PC (or its disk plus the three IDs, which any local Windows user can read without admin rights) can rebuild the key and read the whole database. That includes patient names, CNIC/phone numbers and doctors for controlled-drug sales (`narcotics_register`, Blueprint TS01 Controlled Drug Guard), customer credit balances, costs and margins.
  - **Business impact.** A stolen or resold PC exposes patient and business data. Pakistan's data-protection law is still a bill (not verified here), but patient confidentiality and DRAP record duties already apply; a leak is a reputational and legal risk.
  - **What still protects the data.** A copy of the database file *alone* (without the keyring file and the hardware IDs) cannot be opened. Backups are wrapped with the 128-bit recovery code, not the hardware key (`backup.rs:39-42`), which is good.
  - **Correction (needs an Owner decision; no code in this audit).** Option A: wrap the hardware key with Windows DPAPI (the already-approved `windows` crate, Blueprint 1.10) so the key also needs the Windows user's logon secret. Option B: require BitLocker on the shop PC in the installation checklist. Option A is a code change to a locked decision (Blueprint 1.9, 2.3) and needs approval.

## 9. Sensitive data protection (PARTIAL, HIGH via EA-01)

- **Fact.** No `println!`, `eprintln!` or logger call exists in non-test Rust (grep over `core/src` and `src-tauri/src`). The UI has one `console.error` in the error boundary (`src/screens/ErrorBoundary.tsx:23`), which logs the error, not form data.
- **Fact.** Cost and margin are hidden from cashiers in Rust (DECISIONS lines 48, 71, 121). CSV export has a formula-injection guard (DECISIONS line 185).
- **Fact.** Receipts carry only the pharmacy profile (DECISIONS line 139).
- **Gap.** Protection of the stored patient data depends on EA-01.

## 10. Audit log protection (PASS, tamper-evident)

- **Fact.** `audit_log` is a chained table with `imm_audit_upd` / `imm_audit_del` triggers (`schema.sql:743-744`). `chain_heads` cannot move back (`migrations/0004_sync_quarantine.sql:37-38`). Anchors are written at shift close and backup and printed on the closing slip (Blueprint 1.4; DECISIONS line 68).
- **Fact.** The external anchor (ProgramData file + HKCU registry) is HMAC-marked with a key that is a constant in the program (`core/src/anchor.rs:39-44`). Because the repository is public, anyone can forge that mark. The project documents the anchors as "raise the bar, not tamper-proof" (Blueprint 1.6). Finding **EA-18** (LOW).
- **Fact.** Some MAC comparisons use ordinary string equality (`core/src/receipt.rs:39`, `core/src/anchor.rs:87`). They are local checks, not network-facing, so a timing attack is not practical. LOW, part of EA-18. The LAN signature uses the constant-time `verify_slice` (`core/src/lan.rs:49`).
- **Honest limit (documented, DECISIONS line 95).** Someone with the database key and SQL access can rewrite a chain and its heads together. Only the off-system copies (closing-slip head hash, backup file name) catch that. This is the correct claim: tamper-*evident*, not tamper-*proof*.

## 11. Tauri / IPC hardening (PASS)

- CSP: `default-src 'self'; script-src 'self'; ... connect-src 'self' ipc: http://ipc.localhost` (`src-tauri/tauri.conf.json`, `app.security.csp`). No remote origins.
- Capability: only `core:default` for window `main` (`src-tauri/capabilities/default.json`). No shell, fs, http or dialog plugin.
- `#![forbid(unsafe_code)]` in the core crate (`core/src/lib.rs:3`). The only `unsafe` is the Windows window-focus helper (`src-tauri/src/single_instance.rs:88-112`), Windows-only.
- The browser preview mock is excluded from the Tauri bundle by a build flag (DECISIONS line 88). My `npm run build` produced a separate `mock-*.js` chunk; I did not inspect the Tauri bundle itself (it needs the Tauri CLI build). UNVERIFIED for the shipped bundle.

## 12. LAN security (PASS in code, UNVERIFIED on two PCs)

- Pairing with SPAKE2, 6-digit code, 5 minutes, 5 wrong attempts close it (DECISIONS line 78).
- Every request: AES-GCM body, HMAC over method/path/time/nonce, 60 s skew (`core/src/lan.rs:19`, `:138`), nonce replay cache, constant-time MAC check (`lan.rs:49`).
- A pushing counter may only push rows of its own origin (`core/src/sync.rs:895`), and a row's `counter_id` must equal its origin (`sync.rs:437-441`).
- Default bind is 127.0.0.1; the network listener needs Owner + PIN (DECISIONS line 77).
- Tests for unauthenticated rejection, replay, pairing lockout and convergence exist in `tests_stage6.rs` and passed in my run. **Two real Windows PCs on a shop LAN: UNVERIFIED.**

## 13. Supply chain and CI security (PARTIAL, MEDIUM)

- `npm audit --omit=dev --audit-level=high`: exit 0, "found 0 vulnerabilities" (run by me).
- `cargo audit`: not installed here; installing it would add a tool, so **UNVERIFIED** locally. GitHub's "Dependency audit" job passed on `cfb0e2f` (GitHub check run, read through the API).
- **EA-15 (MEDIUM).** CI runs `cargo audit ... --ignore RUSTSEC-2026-0620 --ignore RUSTSEC-2026-0543` (`.github/workflows/ci.yml:82`).
  - `RUSTSEC-2026-0620` was fixed (DECISIONS line 33; `Cargo.lock` has only `curve25519-dalek 5.1.0`). The ignore is stale and would hide a regression.
  - `RUSTSEC-2026-0543` has no `DECISIONS.md` entry. An undocumented security exception breaks the project's own rule (CLAUDE.md "no change ... without approval"; Blueprint 1.10).
  - **Correction.** Remove the stale ignore; record or remove 0543 with the Owner's approval.
- CI actions use version tags (`@v4`, `@v2`, `@v0`), not commit SHAs. Already an open item (DECISIONS line 13). LOW.
- `spake2 = "=0.5.0-pre.0"` is a pre-release crypto crate (core `Cargo.toml`; DECISIONS line 76). Documented. LOW.
- Dependabot version PRs are switched off until launch (DECISIONS line 179). Security alerts still show on GitHub.

## 14. Standards view (not a certification)

- **OWASP ASVS (general practice).** V2 authentication: argon2id, lockout (meets L1 intent; short numeric PINs are a known POS trade-off). V4 access control: server-side checks on every command (meets). V6 stored cryptography: AES-256 at rest but key derivable from non-secret identifiers (does not meet the intent of protecting keys). V7 logging: no sensitive data in logs (meets). V14 configuration: strict CSP and minimal capabilities (meets).
- **ISO/IEC 27001 (certification standard).** TREZQORA is not certified, and software alone cannot be certified. Controls that would be asked about: A.8.24 use of cryptography (EA-01), A.8.13 backup (see backup file), A.5.15/A.8.2 access control (PASS), A.8.15 logging (PASS), A.8.28 secure coding (strong). A public source repository is an asset-protection decision for the Owner (EA-27, LOW).
- TREZQORA is **not** SAP-certified or ISO-certified. No certification evidence exists in the repository.

## 15. What I could not verify

- The Tauri app crate does not build in this Linux container: `gdk-sys` needs GTK system libraries that are not installed. Installing them would add packages, which the audit rules forbid. So `cargo clippy --all-targets` and `cargo test` for the whole workspace exited 101 here (build failure, not a test failure). The core crate alone passed (see `TESTING_AND_CODE_QUALITY_AUDIT.md`). GitHub's Windows "Verify" job passed on `cfb0e2f`.
- Windows-only code paths: registry anchor, DPAPI (absent), printer spooler, PowerShell machine-ID probe, single-instance lock: UNVERIFIED.
- Real attack tests (penetration test of the LAN port, memory scraping): not done.
