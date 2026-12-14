-- Rollback of v5.2.8 (F4). The Owner's supplier-return PIN limit setting is dropped with its column.
ALTER TABLE app_settings DROP COLUMN supplier_return_pin_above_paisa;
