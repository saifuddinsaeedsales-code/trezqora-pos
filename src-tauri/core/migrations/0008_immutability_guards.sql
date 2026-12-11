-- v5.2.7 (F8, PRINCIPLES_GAP_REPORT section c, P4): additive. Ten BEFORE triggers; no table, column, index, chained field or
-- stored value changes, and no existing row is rewritten. They move into the database rules that were held in Rust only:
--   * a purchase order that is no longer a draft (APPROVED_SENT, PARTIAL, COMPLETED_LOCKED, CANCELLED) and its lines keep
--     their content; status only moves forward (APPROVED_SENT -> PARTIAL / COMPLETED_LOCKED / CANCELLED, PARTIAL ->
--     COMPLETED_LOCKED), cancel_reason is written only with that cancel, the line received_* counters stay with the GRN
--     code, pdf_path (a local file path) stays free; neither the order nor its lines can be deleted;
--   * a COMPLETED_LOCKED cycle count and its lines cannot change or be deleted;
--   * a batch recall can never be changed or deleted.
-- Writing a column with its current value (a LAN sync re-applying the same row) is not a change and is allowed.
-- Rollback (no data loss; Rust keeps its own checks):
--   DROP TRIGGER IF EXISTS imm_po_upd; DROP TRIGGER IF EXISTS imm_po_del; DROP TRIGGER IF EXISTS imm_po_items_upd;
--   DROP TRIGGER IF EXISTS imm_po_items_del; DROP TRIGGER IF EXISTS imm_count_upd; DROP TRIGGER IF EXISTS imm_count_del;
--   DROP TRIGGER IF EXISTS imm_count_items_upd; DROP TRIGGER IF EXISTS imm_count_items_del;
--   DROP TRIGGER IF EXISTS imm_recall_upd; DROP TRIGGER IF EXISTS imm_recall_del;
--   DELETE FROM schema_migrations WHERE version = '5.2.7';
CREATE TRIGGER IF NOT EXISTS imm_po_upd BEFORE UPDATE ON purchase_orders
WHEN OLD.status NOT IN ('DRAFT', 'AUTO_DRAFT') AND (
    NEW.po_number IS NOT OLD.po_number OR NEW.supplier_id IS NOT OLD.supplier_id OR NEW.po_type IS NOT OLD.po_type
    OR NEW.created_by IS NOT OLD.created_by OR NEW.approved_by IS NOT OLD.approved_by OR NEW.approved_at IS NOT OLD.approved_at
    OR NEW.created_at IS NOT OLD.created_at
    OR (NEW.status IS NOT OLD.status AND NOT (
        (OLD.status = 'APPROVED_SENT' AND NEW.status IN ('PARTIAL', 'COMPLETED_LOCKED', 'CANCELLED'))
        OR (OLD.status = 'PARTIAL' AND NEW.status = 'COMPLETED_LOCKED')))
    OR (NEW.cancel_reason IS NOT OLD.cancel_reason AND NOT (OLD.status = 'APPROVED_SENT' AND NEW.status = 'CANCELLED')))
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_po_del BEFORE DELETE ON purchase_orders
WHEN OLD.status NOT IN ('DRAFT', 'AUTO_DRAFT')
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_po_items_upd BEFORE UPDATE ON po_items
WHEN ((SELECT status FROM purchase_orders WHERE id = OLD.po_id) NOT IN ('DRAFT', 'AUTO_DRAFT') AND (
        NEW.po_id IS NOT OLD.po_id OR NEW.medicine_id IS NOT OLD.medicine_id OR NEW.ordered_ea IS NOT OLD.ordered_ea
        OR NEW.expected_foc_ea IS NOT OLD.expected_foc_ea OR NEW.expected_cost_per_ea_paisa IS NOT OLD.expected_cost_per_ea_paisa))
    OR (NEW.po_id IS NOT OLD.po_id AND (SELECT status FROM purchase_orders WHERE id = NEW.po_id) NOT IN ('DRAFT', 'AUTO_DRAFT'))
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_po_items_del BEFORE DELETE ON po_items
WHEN (SELECT status FROM purchase_orders WHERE id = OLD.po_id) NOT IN ('DRAFT', 'AUTO_DRAFT')
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_count_upd BEFORE UPDATE ON cycle_counts
WHEN OLD.status = 'COMPLETED_LOCKED' AND (
    NEW.count_number IS NOT OLD.count_number OR NEW.counter_id IS NOT OLD.counter_id OR NEW.status IS NOT OLD.status
    OR NEW.counted_by IS NOT OLD.counted_by OR NEW.approved_by_owner_id IS NOT OLD.approved_by_owner_id
    OR NEW.created_at IS NOT OLD.created_at OR NEW.completed_at IS NOT OLD.completed_at)
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_count_del BEFORE DELETE ON cycle_counts
WHEN OLD.status = 'COMPLETED_LOCKED'
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_count_items_upd BEFORE UPDATE ON cycle_count_items
WHEN ((SELECT status FROM cycle_counts WHERE id = OLD.cycle_count_id) = 'COMPLETED_LOCKED' AND (
        NEW.cycle_count_id IS NOT OLD.cycle_count_id OR NEW.batch_id IS NOT OLD.batch_id OR NEW.medicine_id IS NOT OLD.medicine_id
        OR NEW.system_ea IS NOT OLD.system_ea OR NEW.physical_counted_ea IS NOT OLD.physical_counted_ea))
    OR (NEW.cycle_count_id IS NOT OLD.cycle_count_id AND (SELECT status FROM cycle_counts WHERE id = NEW.cycle_count_id) = 'COMPLETED_LOCKED')
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_count_items_del BEFORE DELETE ON cycle_count_items
WHEN (SELECT status FROM cycle_counts WHERE id = OLD.cycle_count_id) = 'COMPLETED_LOCKED'
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_recall_upd BEFORE UPDATE ON batch_recalls
WHEN NEW.recall_ref IS NOT OLD.recall_ref OR NEW.medicine_id IS NOT OLD.medicine_id OR NEW.batch_number IS NOT OLD.batch_number
    OR NEW.reason IS NOT OLD.reason OR NEW.created_by IS NOT OLD.created_by OR NEW.created_at IS NOT OLD.created_at
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_recall_del BEFORE DELETE ON batch_recalls
BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
