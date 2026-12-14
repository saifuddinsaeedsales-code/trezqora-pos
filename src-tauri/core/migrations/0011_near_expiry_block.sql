-- v5.2.10 (EA-24, enterprise audit; Batch B item 4): additive. One new app_settings column: when 1, the POS does not
-- sell stock at the screen's near-expiry warning level (30 days or less left, `expiry::NEAR_EXPIRY_WARN_DAYS`), in
-- addition to the existing hard block of expired, recalled and blocked batches. Default 0 = OFF (behaviour unchanged).
-- Only the Owner, with the Owner PIN, changes it (audit-logged). It belongs to the counter it is set on (like the F4
-- supplier-return PIN limit); it is not sent by LAN sync. No existing row, chained field or stored value is rewritten;
-- the existing row takes the default.
-- Rollback (no data loss; the POS then sells near-expiry stock again, as before):
--   ALTER TABLE app_settings DROP COLUMN block_near_expiry_sale;
--   DELETE FROM schema_migrations WHERE version = '5.2.10';
ALTER TABLE app_settings ADD COLUMN block_near_expiry_sale INTEGER NOT NULL DEFAULT 0
    CHECK (block_near_expiry_sale IN (0, 1));
