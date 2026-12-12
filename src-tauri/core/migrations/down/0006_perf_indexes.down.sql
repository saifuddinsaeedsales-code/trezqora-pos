-- Rollback of v5.2.5 (R0). No data loss; the same queries return the same rows, only more slowly.
DROP INDEX IF EXISTS idx_movements_med_type_time;
DROP INDEX IF EXISTS idx_invoices_created;
DROP INDEX IF EXISTS idx_batches_medicine;
DROP INDEX IF EXISTS idx_po_items_medicine;
