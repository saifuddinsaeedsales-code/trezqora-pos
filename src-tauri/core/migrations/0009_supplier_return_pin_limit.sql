-- v5.2.8 (F4, PRINCIPLES_GAP_REPORT section c; Owner decision 11 Dec 2026): additive. One new app_settings column: a
-- supplier return whose paid value (integer paisa, free goods excluded) is above this needs the Owner PIN when the user
-- is not the Owner. Default 500000 paisa = Rs 5,000. Only the Owner, with the Owner PIN, changes it (audit-logged).
-- It belongs to the counter it is set on (like the printer and backup settings); it is not sent by LAN sync.
-- No existing row, chained field or stored value is rewritten; the existing row takes the default.
-- Rollback (no data loss; returns then post without this check only if the Rust check is also removed):
--   ALTER TABLE app_settings DROP COLUMN supplier_return_pin_above_paisa;
--   DELETE FROM schema_migrations WHERE version = '5.2.8';
ALTER TABLE app_settings ADD COLUMN supplier_return_pin_above_paisa INTEGER NOT NULL DEFAULT 500000
    CHECK (supplier_return_pin_above_paisa >= 0);
