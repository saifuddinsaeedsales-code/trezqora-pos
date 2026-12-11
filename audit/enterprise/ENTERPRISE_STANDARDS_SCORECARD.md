# Enterprise Standards Scorecard

Audit base: `main` at `cfb0e2f` (11 Dec 2026). Independent, read-only.
This is an engineering scorecard, not a certification. TREZQORA holds no SAP, ISO 9001, ISO/IEC 27001 or ISO/IEC 25010 certification, and no certification evidence exists in the repository.

## 1. Scoring method (so the number can be checked)

1. Each audited item gets a rating: **PASS = 1**, **PARTIAL = 0.5**, **FAIL = 0**, **UNVERIFIED = 0.5** (half credit, always flagged), **OUT OF SCOPE BY DECISION = not counted**. Items that pass on one PC but are unverified on two PCs count 0.75.
2. Area score (0-10) = average item score x 10.
3. **Cap:** an area with an open HIGH finding is capped at 7.0. An area whose user-facing behaviour was not seen running in the real desktop app is capped at 7.0.
4. Weighted total over nine areas (weights below; they favour money, data and security, which matter most for a pharmacy).
5. **Evidence adjustment:** -3 points because the product runs only on Windows and no part of it was observed running on Windows by me (only GitHub's Windows CI and installer smoke check, which passed).
6. No points were added for documentation, plans or intentions. A feature that exists but is unsafe is PARTIAL or FAIL, not PASS.

## 2. Area scores

| Area | Weight | Items (PASS / PARTIAL / FAIL / UNVERIFIED; OOS) | Raw | Cap | Score | Main reasons |
|---|---|---|---|---|---|---|
| A. Enterprise architecture | 10 | 3 / 4 / 0 / 0; multi-branch OOS | 7.1 | - | **7.1** | Clean core/shell split, offline-first; single lock, EA-03, EA-04, EA-15 |
| B. Database and data integrity | 15 | 4 / 4 / 0 / 0; concurrency 0.75 | 7.5 | - | **7.5** | Triggers, CHECKs, FKs, WAL FULL, atomic postings; EA-05, EA-19, EA-20, EA-36 |
| C. Financial and accounting controls | 15 | 5 / 4 / 0 / 0; double entry OOS | 7.8 | 7.0 (EA-02) | **7.0** | Integer money, immutability, reversal; no period close, duplicate supplier bills, no AP matching |
| D. Inventory and pharmacy controls | 10 | 5 / 3 / 0 / 0; negative stock 0.75 | 8.1 | - | **8.1** | FEFO exact, batch trace, blind count, narcotics; no hold/quarantine, MRP typo check |
| E. Security and authorization | 15 | 5 / 4 / 0 / 0 | 7.8 | 7.0 (EA-01) | **7.0** | Server-side checks, argon2id, PIN approvals; hardware-derived key, Owner self-approval |
| F. SAP-inspired + TREZQORA principles | 10 | SAP 15: 7 / 8 / 0 / 0 = 7.3; TREZQORA 12: 5 / 6 / 1 / 0 = 6.7 | 7.0 | 7.0 (EA-02) | **7.0** | Period close FAIL; others PASS or PARTIAL |
| G. Software engineering quality | 10 | 4 / 5 / 0 / 1; integration 0.75 | 7.0 | - | **7.0** | 309 core + 186 UI tests pass, clippy clean; thin UI/IPC tests, no mutation testing |
| H. Backup, recovery, continuity | 10 | 5 / 4 / 2 / 0 | 6.4 | - | **6.4** | Encrypted verified backups, tested restore; no fsync, no cloud, vendor-dependent rehost |
| I. Professional ERP user experience | 5 | 5 / 3 / 0 / 0 (code reading) | 8.1 | 7.0 (not seen running) | **7.0** | Locked key-map, blocked-post messages, permissions in menus; not walked through on Windows |

Weighted raw total = 7.1x10 + 7.5x15 + 7.0x15 + 8.1x10 + 7.0x15 + 7.0x10 + 7.0x10 + 6.4x10 + 7.0x5, divided by 10 = **71.4**.
Evidence adjustment: **-3**.

## 3. Overall score: **68 / 100**

What 68 means here: the core engine is built with more discipline than most small-business POS software (immutable records, hash chain, integer money, server-side permission checks, strong tests). It is held back by operational controls an ERP is expected to have (period close, stock holds, supplier invoice control), by key custody for data at rest, by backup durability, and by the lack of any test of the real Windows application.

## 4. Item ratings behind the scores

### A. Enterprise architecture
Modular PASS; single source of truth / data ownership PASS; scalability PARTIAL; offline-first PASS; multi-user PARTIAL (multi-branch OOS); dependency management PARTIAL; error handling and recovery PARTIAL.

### B. Database and data integrity
Transaction safety PASS; SQLCipher PASS; FKs and constraints PASS; migration safety PARTIAL; concurrency PASS one PC / UNVERIFIED two PCs (0.75); corruption prevention PARTIAL; atomic operations PASS; backup/restore integrity PARTIAL; DR readiness PARTIAL.

### C. Financial and accounting controls
Double entry OOS; debit/credit balancing (party ledger) PARTIAL; immutable postings PASS; reversal PASS; integer money PASS; precision PASS; tax PARTIAL; reconciliation PARTIAL; duplicate-posting prevention PARTIAL; auditability PASS.

### D. Inventory and pharmacy
Batch tracking PASS; FEFO PASS; expired/recalled/quarantined PARTIAL; adjustments/transfers PARTIAL; purchase and receiving PARTIAL; dead stock and expiry PASS; physical verification PASS; movement history PASS; negative stock PASS locally / PARTIAL after LAN merge (0.75).

### E. Security and authorization
RBAC PASS; backend enforcement PASS; authentication and session PARTIAL; PIN and approvals PASS; separation of duties PARTIAL; privileged actions PASS; encryption at rest PARTIAL; sensitive data PARTIAL; audit log protection PASS.

### F. Principles
See `SAP_INSPIRED_PRINCIPLES_AUDIT.md` tables.

### G. Engineering quality
Rust PASS; React/TS PARTIAL; boundaries PASS; SQL PASS; coverage PARTIAL; integration PASS core / PARTIAL app (0.75); mutation UNVERIFIED; regression PASS; performance PARTIAL; memory PARTIAL; edge cases PARTIAL.

### H. Backup and continuity
Local PASS; USB PASS; LAN/NAS PARTIAL; Google Drive/OneDrive FAIL; managed cloud FAIL; encryption PASS; verification PARTIAL; restore testing PASS; interrupted operations PARTIAL; no-internet continuity PASS; PC-loss continuity PARTIAL.

### I. User experience (from code; not seen running)
- Consistent workflows PASS: one T-code per view, same Ctrl+S post everywhere (DECISIONS line 106; Blueprint 3).
- Clear validation messages PASS: blocked-post reasons on every post screen (DECISIONS line 186).
- Reliable dashboards PARTIAL: live figures, no closed day (EA-02).
- Reporting consistency PARTIAL: shared rules in Rust, tables not uniform (EA-38).
- Permissions reflected in UI PASS: `src/lib/tcodes.ts` `need` lists hide what a user cannot open; Rust still refuses (10 Dec report P7, re-checked).
- Keyboard efficiency PASS: locked key-map, Enter-to-next, barcode auto-trigger (Blueprint 3).
- Professional transaction handling PASS: green flash, background print, reprint mark, crash-safe draft.
- Error prevention PARTIAL: no idempotency (EA-07), no MRP sanity check (EA-35), ignored F8 log errors (EA-22).

## 5. Benchmark view (what kind of standard each row is)

| Reference | Type | How TREZQORA compares |
|---|---|---|
| SAP ERP / S/4HANA operating principles | Design principles (not a certification) | Strong on posting control, immutability, traceability; missing period close and a GL by decision |
| Accounting internal controls (COSO-style) | General practice | Authorization and reversal good; segregation limited to two roles; reconciliation partial |
| ISO 9001 | Certification of a company's quality system | Process evidence exists (DECISIONS, LAST_RUN, red-first tests); a vendor QMS is a company matter, not software |
| ISO/IEC 27001 | Certification of an organisation's ISMS | Software supports access control and logging; key custody (EA-01) and public repository (EA-27) would be questioned |
| ISO/IEC 25010 | Product quality model (not certified) | Functional suitability and reliability good in core; usability and portability not tested on Windows |
| OWASP ASVS | Verification standard (general practice) | Meets most L1 intents; stored-crypto key protection does not |
| Pakistan pharmacy rules (DRAP, provincial drug rules, FBR) | Regulatory | Narcotics register, recall, batch/expiry present; FBR integration out of scope; register format and Rx rules UNVERIFIED |
