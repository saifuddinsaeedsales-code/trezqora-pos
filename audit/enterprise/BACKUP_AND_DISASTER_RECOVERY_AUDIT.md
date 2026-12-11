# Backup, Recovery and Business Continuity Audit

Audit base: `main` at `cfb0e2f`. Read-only. Rating and status words as in `SECURITY_AND_ACCESS_CONTROL_AUDIT.md`.

## 1. Summary

| Item | Rating | Severity | Status |
|---|---|---|---|
| Local backup | PASS | - | Confirmed (code + tests) |
| External drive (USB) backup | PASS (code) | LOW | Confirmed in code; real USB on Windows UNVERIFIED |
| LAN / NAS backup | PARTIAL | LOW | Possible only as a "synced folder" path (UNC accepted by validation); not tested on a NAS |
| Google Drive / OneDrive integration | FAIL vs request / OUT OF SCOPE in build | MEDIUM | No API integration; works only through the vendor's desktop sync folder |
| Optional managed cloud backup | FAIL (not built) | MEDIUM | Blueprint 1.9 layer 4 is not built; `cloud_credentials_enc` unused |
| Backup encryption | PASS | - | SQLCipher DB + recovery-code wrap; no hardware key inside backups |
| Backup verification | PARTIAL | MEDIUM | SHA-256 read-back, but no `fsync`, so the read-back may come from the OS cache |
| Restore testing | PASS | - | Restore, M3 rollback guard and new-PC restore tested and passed |
| Recovery from interrupted operations | PARTIAL | LOW | Postings, migrations and backup files are safe; a power cut in the middle of a restore lands on the first-run screen |
| Business continuity without internet | PASS | - | Nothing in selling, printing, backup-to-disk or licence check uses the internet |
| Continuity after PC loss | PARTIAL | MEDIUM | Data restores with the recovery code alone, but selling waits for a vendor-issued licence for the new PC |

## 2. What exists (facts)

- **Layers written** (`core/src/backup.rs:1-4`, `:141-160`): L2 local folder (or `%LOCALAPPDATA%\TREZQORA\Backups` fallback), L2 USB folder, L3 synced folder. Layer 1 is the SQLite WAL with `synchronous = FULL` (`core/src/db.rs:21-33`).
- **When.** Every 2 hours if something was posted, at least every 24 hours, after a failure wait 15 minutes (`core/src/backup_sched.rs:13-17`); at every shift close (DECISIONS line 68); manual "Back up now" (Owner).
- **Off the lock.** The snapshot runs on a second read-only connection and a worker thread; the counter keeps selling (DECISIONS line 135; `src-tauri/src/commands.rs` `run_backup_now`).
- **Format.** `TZBK1` magic + recovery-only keyring + the SQLCipher-encrypted database bytes (`backup.rs:17`, `:39-53`). The hardware wraps are removed before writing (`keyring.rs:158-166`, `recovery_only`), so a backup is opened only with the 128-bit recovery code.
- **Verification on write.** Written to `.tmp`, renamed, read back, SHA-256 compared, container parsed (`backup.rs:105-120`). SHA-256 and size go into `backup_logs`.
- **Retention.** 30 daily + 12 monthly + everything from the last 48 hours; deletes only after the new file re-reads and parses; never deletes the newest (DECISIONS line 137; `backup.rs:447-512`).
- **Missing folders.** A configured USB or synced folder that is not found is reported, not silently skipped, and does not count as a failed backup (DECISIONS line 166).
- **Restore checks** (`core/src/restore.rs`): read (`:100`), format (`:128-132`), recovery code (`:136-140`), open (`:146`), `PRAGMA integrity_check` (`:151`), chain secret (`:157`), full verifier (`:177`), anchor head from the file name (`:198-202`), rollback comparison against the live database (`:644-674`), then the file switch with put-back on failure (`:355-392`).

## 3. Tests I ran (all passed, `cargo test -p trezqora-core`, exit 0)

- `tests_stage6` restore integrity and refused wrong code.
- `tests_m3_restore`: an older backup is refused when it would drop posted records; the Owner can accept with PIN; `RESTORE_ROLLBACK` is written.
- `tests_new_pc_restore::new_pc_restore_rehost_sign_in_and_verify`: on a different machine ID the backup restores with the recovery code, the old licence is refused, a new licence rehosts, sign-in works, data present, verifier OK. This answers the audit request "restore on a new PC with a different machine ID": **PASS in a simulated machine ID**. A real second Windows PC: UNVERIFIED.
- `tests_backup_missing`, `tests_r0` (scheduled backup, retention, off-lock snapshot), `tests_dbverify`.

## 4. Findings

### EA-05 Backup and key-file writes are not flushed to disk (MEDIUM, Partially verified)

- **Fact.** `write_verified` does `std::fs::write(tmp)`, `std::fs::rename(tmp, final)`, then `std::fs::read(final)` and compares hashes (`core/src/backup.rs:105-120`). There is no `File::sync_all` before the rename and no directory flush. `Keyring::save` is the same pattern (`core/src/keyring.rs:168-172`), and so is the anchor file (`core/src/anchor.rs:46-51`).
- **Risk.** On Windows the read-back is normally served from the file cache, so it proves the bytes reached the cache, not the USB stick or the disk. If the USB stick is pulled or power is cut right after the backup, the file can be short or empty while `backup_logs` says OK.
- **Worst case.** The keyring file (`keyring.json`) is rewritten at boot after a hardware part change (`core/src/app.rs:495-498`) and at rehost/restore. If power fails during that write, the file can be empty after restart. The database is intact, but it cannot be opened until the Owner restores a backup with the recovery code. The newest backup can be up to 2 hours older than the database, and M3 cannot compare because the live database will not open. Data posted since that backup would be lost.
- **Business impact.** Rare, but it is exactly the moment (power cut) a pharmacy in Pakistan sees often.
- **Correction.** `sync_all()` on the temp file before rename (and on the directory where possible) for backups, keyring and anchor; for the keyring, keep the previous file as `keyring.json.bak` until the new one is flushed. Small, no new dependency.
- **Not reproduced.** A real power cut on Windows was not tested.

### EA-06 Backup holds the whole database in memory several times (MEDIUM, Partially verified)

- **Fact.** `snapshot_db` copies the DB to a temp file and returns `std::fs::read(tmp)` as one `Vec<u8>` (`backup.rs:79-102`). `container_bytes` builds a second full-size `Vec` (`backup.rs:44-53`). `write_verified` reads the file back as a third (`backup.rs:111`). Restore reads the whole backup into memory too.
- **Risk.** Peak memory is about three times the database size. The Blueprint reference PC has 4 GB RAM (`docs/BLUEPRINT.md:11`). A database of several hundred MB (a few years of a busy shop) can make the backup fail or slow the PC while the counter is selling.
- **Evidence of size.** See `ARCHITECTURE_AND_DATABASE_AUDIT.md` section 9 for the database size and backup time I measured at 100,000 medicines / 100,000 invoices.
- **Correction.** Stream the container (write header, then copy the snapshot file in chunks while hashing). No new dependency.

### EA-16 No cloud backup and no Google Drive / OneDrive integration (MEDIUM, Confirmed)

- **Fact.** Blueprint 1.9 lists "(4) optional cloud upload via `offline_job_queue`". R0 states it was not built (DECISIONS line 136). `app_settings.cloud_credentials_enc` exists (`schema.sql:50`) but no code reads or writes it (grep).
- **What works today.** The Owner can point the "synced folder" (L3) at the local Google Drive or OneDrive desktop folder; the vendor's client uploads it. TREZQORA does not know whether the upload succeeded.
- **Business impact.** If the shop is burgled or burns and the USB stick was next to the PC, the only off-site copy depends on a third-party client the app cannot see. Owners often think "it is in the cloud" when the client was signed out weeks ago.
- **Correction options (each needs Owner approval; some cost money or add dependencies):** (a) document and test the synced-folder method and show the folder's last-modified age; (b) a real upload connector (new HTTP dependency, credentials, privacy review). Until then, rate as a gap, not a defect of what was promised for launch.

### EA-14 New-PC continuity depends on the vendor (MEDIUM, Confirmed)

- **Fact.** After a restore on a new PC, boot maps `LicenseError::WrongMachine` to the rehost screen (`src-tauri/src/state.rs:103-108`). Rehost needs a licence key for the new machine ID, signed by the vendor (Blueprint 1.6; DECISIONS lines 163, 181). There is no grace period on a hardware change.
- **Business impact.** Data is safe with the recovery code alone (good), but the shop cannot sell until the vendor answers. If the vendor is unreachable on a Friday evening, the shop sells by hand.
- **Note.** The vendor console's rehost format was not checkable: the console is outside the repository (LAST_RUN item 7; roadmap item 5).
- **Correction (Owner decision).** A short, signed emergency grace on a fresh restore (for example 72 hours, once per licence), or pre-issued backup licences. This changes the licensing decision, so it is only a recommendation.

### EA-36 Power cut during a restore lands on the first-run screen (LOW, Partially verified)

- **Fact.** The switch renames the live DB to `.pre-restore-<stamp>`, renames the keyring, then renames the restored DB into place and saves the keyring (`restore.rs:361-378`). If the process dies between those steps, `is_initialized` (`core/src/app.rs:45-47`) sees no DB or no keyring and the app shows the First-Time Wizard. Nothing at boot looks for `.pre-restore-*` files.
- **Business impact.** Very small window, but a scared owner may run the Wizard and start a new, empty shop. The old data is still on disk and can be put back by hand.
- **Correction.** At boot, if `trezqora.db` or `keyring.json` is missing and a `.pre-restore-*` pair exists, show "an interrupted restore was found" instead of the Wizard.

### EA-05b Backup file has no internal integrity code (LOW, design note)

- The container has no MAC of its own. Integrity on a new PC relies on SQLCipher's per-page HMAC (default in SQLCipher 4), `integrity_check` and the full verifier at restore. That is sufficient in practice. The SHA-256 recorded in `backup_logs` is only available on the PC that wrote it. No action needed; noted for completeness.

## 5. Recovery from interrupted operations

| Operation | Behaviour on crash or power cut | Rating |
|---|---|---|
| Sale, return, GRN, voucher, shift close | One SQLite SAVEPOINT; WAL + `synchronous = FULL`; either all rows or none (`core/src/db.rs:88-127`) | PASS |
| Open bill on screen | CP-30 draft in the encrypted DB after each change; re-priced on resume (DECISIONS lines 126-132) | PASS |
| Migration | Verified file copy + `quick_check` before the first pending migration; each migration in its own transaction (`core/src/migrations.rs:90-119`; `app.rs:611-624`) | PASS |
| Backup file | Written to `.tmp` and renamed; leftovers older than 1 hour removed (DECISIONS line 137) | PASS (but see EA-05) |
| Keyring rewrite | Write + rename, no flush (EA-05) | PARTIAL |
| Restore file switch | Put-back on error; no recovery after a crash mid-switch (EA-36) | PARTIAL |
| Printing | After commit, background thread; failure raises `print_failed`, reprint is logged (DECISIONS line 60) | PASS |

## 6. Business continuity without internet (PASS)

- No HTTP client crate exists in the dependency list (`src-tauri/core/Cargo.toml`; FBR transport is `NotConfigured`, DECISIONS line 74). Licence check is offline Ed25519. Backups go to local paths. LAN sync uses the shop LAN only, and a secondary keeps selling when the primary is down (Blueprint 1.7).
- WhatsApp PO sharing opens a `wa.me` link; if it fails, the job stays queued (DECISIONS line 35).

## 7. Disaster-recovery readiness (what the Owner must do; no code)

1. Keep the printed recovery code away from the PC (it is the only key to every backup).
2. Configure the USB folder and plug the stick in daily; take it home.
3. Point the synced folder at a cloud desktop folder and check the cloud client weekly (EA-16).
4. Keep every shift-closing slip (it carries the off-system chain head).
5. Agree with the vendor how fast a rehost licence is issued (EA-14).
6. Rehearse once: restore the latest backup on a spare PC (the test exists in code; it has not been done on Windows).

## 8. Not verified here

- Real USB, NTFS rename behaviour, UNC/NAS paths, OneDrive/Google Drive folders, Windows power-cut behaviour: UNVERIFIED (no Windows machine).
- Restore through the real TV04 screen and the Wizard "Restore from backup" button: UNVERIFIED (Tauri app not buildable here).
