-- v5.2.5 (R0, F-01/F-02): additive read-path indexes. No table, column, trigger, chained field or stored value changes.
-- Rollback: every statement below is reversible without data loss: DROP INDEX IF EXISTS <name>; then
-- DELETE FROM schema_migrations WHERE version = '5.2.5'. The queries still return the same rows, only more slowly.
-- Dead stock: last SALE_OUT per medicine was a full scan of stock_movements for every medicine.
CREATE INDEX IF NOT EXISTS idx_movements_med_type_time ON stock_movements(medicine_id, movement_type, created_at);
-- Velocity Auto-PO: the last 30 days of invoices by date (sale lines are then reached through idx_sales_items_invoice).
CREATE INDEX IF NOT EXISTS idx_invoices_created ON sales_invoices(created_at);
-- Latest paid batch cost per medicine, and "is this medicine already on an open PO".
CREATE INDEX IF NOT EXISTS idx_batches_medicine ON stock_batches(medicine_id, id);
CREATE INDEX IF NOT EXISTS idx_po_items_medicine ON po_items(medicine_id);
