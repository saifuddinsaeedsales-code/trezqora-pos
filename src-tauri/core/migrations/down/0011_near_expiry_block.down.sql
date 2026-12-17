-- Rollback of v5.2.10 (EA-24). The near-expiry sale block setting is dropped with its column.
ALTER TABLE app_settings DROP COLUMN block_near_expiry_sale;
