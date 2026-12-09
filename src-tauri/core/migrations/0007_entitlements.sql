-- v5.2.6 (R2-A, LD-3): additive. One new local table; no existing table, column, trigger, chained field or stored value changes.
-- It holds only (a) the newest licence `issued_at` / `license_id` ever applied here (replay protection), (b) the licence profile
-- MODE|CURRENCY|TAX_MODE fixed for this installation, (c) an informational JSON copy of the applied entitlements.
-- Modules are NEVER read from this table: they always come from the signed licence payload, re-verified at every boot,
-- so editing this table grants nothing. The table is local to each PC and is not part of LAN sync.
-- Rollback (no data loss; the app keeps working on the signed licence alone, with replay protection still held by the anchor):
--   DROP TABLE IF EXISTS entitlement_state;
--   DELETE FROM schema_migrations WHERE version = '5.2.6';
CREATE TABLE IF NOT EXISTS entitlement_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    highest_issued_at TEXT NOT NULL,
    highest_license_id TEXT NOT NULL,
    profile TEXT NOT NULL,
    ent_json TEXT NOT NULL CHECK (json_valid(ent_json)),
    applied_at TEXT NOT NULL
);
