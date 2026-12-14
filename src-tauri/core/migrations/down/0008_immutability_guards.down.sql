-- Rollback of v5.2.7 (F8). No data loss; Rust keeps its own checks.
DROP TRIGGER IF EXISTS imm_po_upd;
DROP TRIGGER IF EXISTS imm_po_del;
DROP TRIGGER IF EXISTS imm_po_items_upd;
DROP TRIGGER IF EXISTS imm_po_items_del;
DROP TRIGGER IF EXISTS imm_count_upd;
DROP TRIGGER IF EXISTS imm_count_del;
DROP TRIGGER IF EXISTS imm_count_items_upd;
DROP TRIGGER IF EXISTS imm_count_items_del;
DROP TRIGGER IF EXISTS imm_recall_upd;
DROP TRIGGER IF EXISTS imm_recall_del;
