# Executive Summary: TREZQORA Enterprise Standards Audit

- **What was audited:** `main` at commit `cfb0e2f`, 11 December 2026.
- **How:** independent, read-only. I read the code, ran the project's own tests, and ran a 100,000-medicine speed test. No source code was changed.
- **Branch:** `claude/enterprise-audit`. The 11 files are in `audit/enterprise/`.

## Verdict in one paragraph

TREZQORA's transaction engine is built with real enterprise discipline:
- Money is in integer paisa.
- Posted records cannot be edited or deleted; triggers and a keyed hash chain protect them.
- Every posting goes through one guarded gate.
- Permissions are checked in Rust on every command.
- Corrections are made with reversal documents.
- 309 core tests and 186 screen-logic tests pass.

It works fully offline, and counter actions take milliseconds at 100,000 medicines.

The weaknesses are mostly in operational controls that a full ERP has and TREZQORA does not yet have:
- no day or period close;
- no stock hold or quarantine;
- no duplicate check on supplier invoices;
- supplier payments are not matched to bills;
- two users can share one drawer with separate shifts.

There are also weaknesses in key custody and backup durability:
- the database key can be rebuilt from the PC's hardware IDs;
- backup and key files are not flushed to disk.

Finally, nothing was seen running on Windows; the only Windows evidence is GitHub's Windows build and installer smoke check, which passed.

**Overall score: 68 / 100.** Ready for a **controlled single-PC pilot** with a few operating rules. **Not yet ready for commercial release.**

## Scores by area (0-10)

| Area | Score |
|---|---|
| Inventory and pharmacy controls | 8.1 |
| Database and data integrity | 7.5 |
| Enterprise architecture | 7.1 |
| Financial and accounting controls | 7.0 (capped: no period close) |
| Security and authorization | 7.0 (capped: key custody) |
| SAP-inspired and TREZQORA principles | 7.0 (capped: no period close) |
| Software engineering quality | 7.0 |
| User experience (code only, not seen running) | 7.0 (capped) |
| Backup, recovery and continuity | 6.4 |

Method: `ENTERPRISE_STANDARDS_SCORECARD.md`.

## Findings at a glance

- **CRITICAL:** none.
- **HIGH (2):**
  - **EA-01:** the database can be read by anyone who has the PC, because the key comes from hardware IDs.
  - **EA-02:** there is no day or period close.
- **MEDIUM (15):** for example:
  - the "Verify hash chain" button freezes the counter (EA-03);
  - files are not flushed to disk (EA-05);
  - the backup holds the database in memory three times (EA-06);
  - a shared drawer across shifts (EA-08);
  - no force-close of an abandoned shift (EA-09);
  - duplicate supplier bills are possible (EA-10);
  - no supplier ageing (EA-11);
  - no stock hold (EA-12);
  - selling on a new PC waits for the vendor (EA-14);
  - an undocumented CI security exception (EA-15);
  - no cloud backup (EA-16);
  - thin UI and command-layer tests (EA-17);
  - two roles only (EA-21);
  - speed not measured on the pilot PC (EA-23);
  - no Windows walk-through (EA-41).
- **LOW:** 23 items.
- **Out of scope by decision (not scored):**
  - double-entry general ledger;
  - FBR connector;
  - multi-branch cloud sync.

Every finding has file:line evidence in `FINDINGS_REGISTER.md`.

## Earlier audit findings: all re-checked

The four pre-pilot fixes M1-M4 are closed in the current code and their tests pass. So are the tax-mode check C2, the self-approval fixes F1-F4 and the database guards F8. Day close F9 is still only a plan.

## What the Owner needs to decide

1. Approve the first three fixes: file flushing (EA-05), chain check off the lock (EA-03), and day close F9 (EA-02, answer its four questions).
2. Choose key protection: DPAPI in code, or BitLocker as a rule (EA-01). This touches a locked decision.
3. Shift rule: one open shift per PC (EA-08). This changes a Stage 4 rule.
4. The CI security exception `RUSTSEC-2026-0543` (EA-15).
5. Make the repository private (EA-27).

## What was not verified

- Anything on Windows: start-up time, printing, registry, installer on a clean PC, USB/NAS backups.
- Two real PCs on a LAN.
- The Tauri app crate. It does not build in this Linux container without GTK, and installing it is outside the audit rules.
- Coverage and mutation testing (no tool installed).
- `cargo audit` locally. GitHub's audit job passed.
- Regulatory fit (DRAP, provincial rules, FBR, tax).

## Files in this folder

1. `EXECUTIVE_SUMMARY.md` (this file)
2. `ENTERPRISE_STANDARDS_SCORECARD.md`
3. `SAP_INSPIRED_PRINCIPLES_AUDIT.md`
4. `ARCHITECTURE_AND_DATABASE_AUDIT.md`
5. `SECURITY_AND_ACCESS_CONTROL_AUDIT.md`
6. `FINANCIAL_AND_INVENTORY_CONTROLS_AUDIT.md`
7. `TESTING_AND_CODE_QUALITY_AUDIT.md`
8. `BACKUP_AND_DISASTER_RECOVERY_AUDIT.md`
9. `FINDINGS_REGISTER.md`
10. `PRIORITIZED_REMEDIATION_ROADMAP.md`
11. `FINAL_ENTERPRISE_READINESS_ASSESSMENT.md`

**Audit only. No fixes were made. Nothing will be changed without the Owner's explicit approval.**
