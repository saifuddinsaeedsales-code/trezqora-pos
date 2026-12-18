# R0 / R1 runbook: upgrade, recovery and rollback

Applies to schema 5.2.5 (migration `0006_perf_indexes.sql`) and the R0/R1 application changes. Nothing here deletes or resets customer data.

## 1. What the upgrade does to an existing database
1. On start the app sees migration 5.2.5 pending. Because the database already holds data, it first checkpoints the WAL and makes a **verified copy** `trezqora.premigrate-<timestamp>` beside the database (size equal, opens with the key, `quick_check` = ok). If the copy fails nothing is changed and the app does not start the migration.
2. It runs `0006_perf_indexes.sql` in **one transaction**: four `CREATE INDEX IF NOT EXISTS` statements. A failure rolls everything back (tested).
3. No table, column, trigger, chained field or stored value changes. Hash chains, anchors and the verifier are untouched.
4. Index creation time grows with the data. Measured (debug build on a 4-CPU container, 50,000 medicines, 1,000,000 movements, 300,000 invoices): all four indexes built in 1.56 s (`audit/evidence/r0_perf_50k_1M_300k.txt`; later runs in `audit/evidence/bench_migration_up_rollback_50k_1M_300k.txt`). Not measured on a customer PC.

## 2. Rolling back the application (older build)
An older build ignores the extra indexes and works unchanged on a 5.2.5 database. If you still want the exact 5.2.4 state, with the application closed, open the database with the Owner's tooling and run:
```sql
DROP INDEX IF EXISTS idx_movements_med_type_time;
DROP INDEX IF EXISTS idx_invoices_created;
DROP INDEX IF EXISTS idx_batches_medicine;
DROP INDEX IF EXISTS idx_po_items_medicine;
DELETE FROM schema_migrations WHERE version = '5.2.5';
```
Data is not affected; reports that used the indexes become slower again (Dead Stock and Auto-PO can take minutes on large histories). Re-installing the new build re-applies the migration (tested).

## 3. Recovering from a bad upgrade
Restore the `trezqora.premigrate-<timestamp>` file next to the database (close the app, rename the current `trezqora.db` aside, copy the premigrate file to `trezqora.db`), or use TV04 Encrypted Backup & Restore with a `.trezbackup` and the Owner recovery code. Keep the failed file; do not delete it.

## 4. Backups, scheduled backups and retention
- Where: the local folder (default `%LOCALAPPDATA%\TREZQORA\Backups`), the USB folder when the drive is present, the synced folder when it exists. Set them in TV09 Settings; "Test backup folders" proves each one is writable without making a backup.
- When: every shift close, about every 2 hours when something was posted, and at least daily while the app is open. After a failure it retries after 15 minutes. A PC that was off simply takes one backup when the app is next running.
- Failures: each destination has a `backup_logs` row (SUCCESS or FAILED with the reason); a failed destination also writes a chained `BACKUP_FAILED` audit row; the Owner sees a banner. A failed destination never stops the others.
- Retention: 30 daily + 12 monthly + every backup of the last 48 hours. Retention runs only after the new backup re-read and verified, never removes the newest backup, and never touches files that are not `trezqora_*.trezbackup`. Business records are never purged.
- Restore: TV04 with the backup file and the Owner recovery code (unchanged).
- Off-site copy: the synced folder (OneDrive / Google Drive for desktop); a warning shows when it has no good copy for more than 26 hours. Owner steps: `docs/BACKUP_SYNC_FOLDER.md`.

## 5. If a scheduled backup keeps failing
Open TV09 Settings: the banner shows the last failure reason. Typical causes: USB drive removed (not an error: it is skipped), folder on a disconnected network share, drive full. Fix the folder or free space; the next attempt is within 15 minutes, or press "Back up now".

## 6. Shop timezone (Settings, Owner + Owner PIN, main counter)
- Accepts only the listed IANA names with no daylight saving (Asia/Karachi is the default). Close every open shift first.
- Nothing stored is rewritten: invoice, movement, audit and shift timestamps stay exactly as saved (UTC). What changes is where the calendar day is cut from now on: sales/margin reports, day-end figures, the Dashboard day, expiry and FEFO dates all use the new zone, **including when you look at past dates** (a sale at 20:00 UTC is 8 Dec in Karachi and 7 Dec in Riyadh). Shift records and blind closing use their own timestamps and are not re-cut.
- Every change and every wrong-PIN attempt is in the audit log. To undo, set the old zone again (same screen).
