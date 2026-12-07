-- v5.2.2 (Stage 6): LAN sync capture (Blueprint 1.7). Generated once from schema v5.2.0 and kept static.
-- `lan_local` holds this install's own counter id and the sync switches. While `lan_enabled = 1` and the app is not
-- applying remote rows, every insert/update of a synced table appends a snapshot of the row to `lan_sync_outbox`.
-- Deletes of the four editable child tables are sent as operation UPDATE with payload {"id":..,"_deleted":1}
-- (the outbox CHECK allows INSERT/UPDATE only). Cache columns (remaining_ea, returned_ea, balances) and the user's
-- local PIN-lockout state are not captured: receivers recompute or keep their own. `listen_lan` = 0 keeps the sync
-- server on 127.0.0.1 (default); the Owner turns it on to let paired counters connect.
CREATE TABLE IF NOT EXISTS lan_local (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    self_counter_id INTEGER NOT NULL DEFAULT 1,
    lan_enabled INTEGER NOT NULL DEFAULT 0 CHECK (lan_enabled IN (0,1)),
    applying INTEGER NOT NULL DEFAULT 0 CHECK (applying IN (0,1)),
    listen_lan INTEGER NOT NULL DEFAULT 0 CHECK (listen_lan IN (0,1)), -- 0 = sync server bound to 127.0.0.1 only
    lan_port INTEGER NOT NULL DEFAULT 47815 CHECK (lan_port BETWEEN 1024 AND 65535)
);
INSERT OR IGNORE INTO lan_local(id) VALUES (1);
CREATE INDEX IF NOT EXISTS idx_outbox_origin ON lan_sync_outbox(origin_counter_id, id);

CREATE TRIGGER IF NOT EXISTS lan_ins_users AFTER INSERT ON users WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'users', NEW.id, 'INSERT', NEW.entity_version, json_object('id', NEW.id, 'username', NEW.username, 'full_name', NEW.full_name, 'role', NEW.role, 'pin_hash', NEW.pin_hash, 'entity_version', NEW.entity_version, 'permissions_json', NEW.permissions_json, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_users AFTER UPDATE OF username, full_name, role, pin_hash, entity_version, permissions_json, is_active, created_at ON users WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'users', NEW.id, 'UPDATE', NEW.entity_version, json_object('id', NEW.id, 'username', NEW.username, 'full_name', NEW.full_name, 'role', NEW.role, 'pin_hash', NEW.pin_hash, 'entity_version', NEW.entity_version, 'permissions_json', NEW.permissions_json, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_suppliers AFTER INSERT ON suppliers WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'suppliers', NEW.id, 'INSERT', NEW.entity_version, json_object('id', NEW.id, 'supplier_code', NEW.supplier_code, 'name', NEW.name, 'whatsapp_phone', NEW.whatsapp_phone, 'address', NEW.address, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_suppliers AFTER UPDATE OF supplier_code, name, whatsapp_phone, address, entity_version, is_active, created_at ON suppliers WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'suppliers', NEW.id, 'UPDATE', NEW.entity_version, json_object('id', NEW.id, 'supplier_code', NEW.supplier_code, 'name', NEW.name, 'whatsapp_phone', NEW.whatsapp_phone, 'address', NEW.address, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_customers AFTER INSERT ON customers WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'customers', NEW.id, 'INSERT', NEW.entity_version, json_object('id', NEW.id, 'customer_code', NEW.customer_code, 'name', NEW.name, 'phone', NEW.phone, 'cnic', NEW.cnic, 'credit_limit_paisa', NEW.credit_limit_paisa, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_customers AFTER UPDATE OF customer_code, name, phone, cnic, credit_limit_paisa, entity_version, is_active, created_at ON customers WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'customers', NEW.id, 'UPDATE', NEW.entity_version, json_object('id', NEW.id, 'customer_code', NEW.customer_code, 'name', NEW.name, 'phone', NEW.phone, 'cnic', NEW.cnic, 'credit_limit_paisa', NEW.credit_limit_paisa, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_medicines AFTER INSERT ON medicines WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'medicines', NEW.id, 'INSERT', NEW.entity_version, json_object('id', NEW.id, 'product_code', NEW.product_code, 'brand_name', NEW.brand_name, 'generic_formula', NEW.generic_formula, 'strength', NEW.strength, 'manufacturer', NEW.manufacturer, 'dosage_form', NEW.dosage_form, 'storage_temp', NEW.storage_temp, 'pack_label', NEW.pack_label, 'dedup_signature', NEW.dedup_signature, 'strips_per_box', NEW.strips_per_box, 'ea_per_strip', NEW.ea_per_strip, 'ml_per_bottle', NEW.ml_per_bottle, 'rack_location', NEW.rack_location, 'default_supplier_id', NEW.default_supplier_id, 'min_stock_ea', NEW.min_stock_ea, 'tax_bp', NEW.tax_bp, 'is_controlled_drug', NEW.is_controlled_drug, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_medicines AFTER UPDATE OF product_code, brand_name, generic_formula, strength, manufacturer, dosage_form, storage_temp, pack_label, dedup_signature, strips_per_box, ea_per_strip, ml_per_bottle, rack_location, default_supplier_id, min_stock_ea, tax_bp, is_controlled_drug, entity_version, is_active, created_at ON medicines WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'medicines', NEW.id, 'UPDATE', NEW.entity_version, json_object('id', NEW.id, 'product_code', NEW.product_code, 'brand_name', NEW.brand_name, 'generic_formula', NEW.generic_formula, 'strength', NEW.strength, 'manufacturer', NEW.manufacturer, 'dosage_form', NEW.dosage_form, 'storage_temp', NEW.storage_temp, 'pack_label', NEW.pack_label, 'dedup_signature', NEW.dedup_signature, 'strips_per_box', NEW.strips_per_box, 'ea_per_strip', NEW.ea_per_strip, 'ml_per_bottle', NEW.ml_per_bottle, 'rack_location', NEW.rack_location, 'default_supplier_id', NEW.default_supplier_id, 'min_stock_ea', NEW.min_stock_ea, 'tax_bp', NEW.tax_bp, 'is_controlled_drug', NEW.is_controlled_drug, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_medicine_barcodes AFTER INSERT ON medicine_barcodes WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'medicine_barcodes', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'medicine_id', NEW.medicine_id, 'barcode', NEW.barcode, 'pack_multiplier_ea', NEW.pack_multiplier_ea, 'label', NEW.label), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_medicine_barcodes AFTER UPDATE OF medicine_id, barcode, pack_multiplier_ea, label ON medicine_barcodes WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'medicine_barcodes', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'medicine_id', NEW.medicine_id, 'barcode', NEW.barcode, 'pack_multiplier_ea', NEW.pack_multiplier_ea, 'label', NEW.label), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_del_medicine_barcodes AFTER DELETE ON medicine_barcodes WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'medicine_barcodes', OLD.id, 'UPDATE', 1, json_object('id', OLD.id, '_deleted', 1), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_discount_rules AFTER INSERT ON discount_rules WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'discount_rules', NEW.id, 'INSERT', NEW.entity_version, json_object('id', NEW.id, 'scope_type', NEW.scope_type, 'medicine_id', NEW.medicine_id, 'target_value', NEW.target_value, 'discount_bp', NEW.discount_bp, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'updated_by', NEW.updated_by, 'updated_at', NEW.updated_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_discount_rules AFTER UPDATE OF scope_type, medicine_id, target_value, discount_bp, entity_version, is_active, updated_by, updated_at ON discount_rules WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'discount_rules', NEW.id, 'UPDATE', NEW.entity_version, json_object('id', NEW.id, 'scope_type', NEW.scope_type, 'medicine_id', NEW.medicine_id, 'target_value', NEW.target_value, 'discount_bp', NEW.discount_bp, 'entity_version', NEW.entity_version, 'is_active', NEW.is_active, 'updated_by', NEW.updated_by, 'updated_at', NEW.updated_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_salt_interactions AFTER INSERT ON salt_interactions WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'salt_interactions', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'salt_a', NEW.salt_a, 'salt_b', NEW.salt_b, 'severity', NEW.severity, 'warning_note', NEW.warning_note), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_salt_interactions AFTER UPDATE OF salt_a, salt_b, severity, warning_note ON salt_interactions WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'salt_interactions', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'salt_a', NEW.salt_a, 'salt_b', NEW.salt_b, 'severity', NEW.severity, 'warning_note', NEW.warning_note), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_del_salt_interactions AFTER DELETE ON salt_interactions WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'salt_interactions', OLD.id, 'UPDATE', 1, json_object('id', OLD.id, '_deleted', 1), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_prescription_kits AFTER INSERT ON prescription_kits WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'prescription_kits', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'kit_code', NEW.kit_code, 'kit_name', NEW.kit_name, 'is_active', NEW.is_active), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_prescription_kits AFTER UPDATE OF kit_code, kit_name, is_active ON prescription_kits WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'prescription_kits', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'kit_code', NEW.kit_code, 'kit_name', NEW.kit_name, 'is_active', NEW.is_active), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_prescription_kit_items AFTER INSERT ON prescription_kit_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'prescription_kit_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'kit_id', NEW.kit_id, 'medicine_id', NEW.medicine_id, 'qty_ea', NEW.qty_ea), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_prescription_kit_items AFTER UPDATE OF kit_id, medicine_id, qty_ea ON prescription_kit_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'prescription_kit_items', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'kit_id', NEW.kit_id, 'medicine_id', NEW.medicine_id, 'qty_ea', NEW.qty_ea), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_del_prescription_kit_items AFTER DELETE ON prescription_kit_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'prescription_kit_items', OLD.id, 'UPDATE', 1, json_object('id', OLD.id, '_deleted', 1), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_purchase_orders AFTER INSERT ON purchase_orders WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'purchase_orders', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'po_number', NEW.po_number, 'supplier_id', NEW.supplier_id, 'po_type', NEW.po_type, 'status', NEW.status, 'created_by', NEW.created_by, 'approved_by', NEW.approved_by, 'approved_at', NEW.approved_at, 'pdf_path', NEW.pdf_path, 'cancel_reason', NEW.cancel_reason, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_purchase_orders AFTER UPDATE OF po_number, supplier_id, po_type, status, created_by, approved_by, approved_at, pdf_path, cancel_reason, created_at ON purchase_orders WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'purchase_orders', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'po_number', NEW.po_number, 'supplier_id', NEW.supplier_id, 'po_type', NEW.po_type, 'status', NEW.status, 'created_by', NEW.created_by, 'approved_by', NEW.approved_by, 'approved_at', NEW.approved_at, 'pdf_path', NEW.pdf_path, 'cancel_reason', NEW.cancel_reason, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_po_items AFTER INSERT ON po_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'po_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'po_id', NEW.po_id, 'medicine_id', NEW.medicine_id, 'ordered_ea', NEW.ordered_ea, 'expected_foc_ea', NEW.expected_foc_ea, 'received_ea', NEW.received_ea, 'received_foc_ea', NEW.received_foc_ea, 'expected_cost_per_ea_paisa', NEW.expected_cost_per_ea_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_po_items AFTER UPDATE OF po_id, medicine_id, ordered_ea, expected_foc_ea, received_ea, received_foc_ea, expected_cost_per_ea_paisa ON po_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'po_items', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'po_id', NEW.po_id, 'medicine_id', NEW.medicine_id, 'ordered_ea', NEW.ordered_ea, 'expected_foc_ea', NEW.expected_foc_ea, 'received_ea', NEW.received_ea, 'received_foc_ea', NEW.received_foc_ea, 'expected_cost_per_ea_paisa', NEW.expected_cost_per_ea_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_del_po_items AFTER DELETE ON po_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'po_items', OLD.id, 'UPDATE', 1, json_object('id', OLD.id, '_deleted', 1), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_grns AFTER INSERT ON grns WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'grns', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'grn_number', NEW.grn_number, 'counter_id', NEW.counter_id, 'po_id', NEW.po_id, 'supplier_id', NEW.supplier_id, 'supplier_invoice_no', NEW.supplier_invoice_no, 'total_cost_paisa', NEW.total_cost_paisa, 'received_by', NEW.received_by, 'items_digest', NEW.items_digest, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_grn_items AFTER INSERT ON grn_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'grn_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'grn_id', NEW.grn_id, 'po_item_id', NEW.po_item_id, 'medicine_id', NEW.medicine_id, 'batch_number', NEW.batch_number, 'expiry_date', NEW.expiry_date, 'drap_serial', NEW.drap_serial, 'received_ea', NEW.received_ea, 'received_foc_ea', NEW.received_foc_ea, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa, 'mrp_per_ea_paisa', NEW.mrp_per_ea_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_stock_batches AFTER INSERT ON stock_batches WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'stock_batches', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'medicine_id', NEW.medicine_id, 'grn_id', NEW.grn_id, 'grn_item_id', NEW.grn_item_id, 'po_item_id', NEW.po_item_id, 'batch_number', NEW.batch_number, 'expiry_date', NEW.expiry_date, 'drap_serial', NEW.drap_serial, 'is_foc', NEW.is_foc, 'batch_status', NEW.batch_status, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa, 'mrp_per_ea_paisa', NEW.mrp_per_ea_paisa, 'initial_ea', NEW.initial_ea, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_stock_batches AFTER UPDATE OF medicine_id, grn_id, grn_item_id, po_item_id, batch_number, expiry_date, drap_serial, is_foc, batch_status, cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, created_at ON stock_batches WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'stock_batches', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'medicine_id', NEW.medicine_id, 'grn_id', NEW.grn_id, 'grn_item_id', NEW.grn_item_id, 'po_item_id', NEW.po_item_id, 'batch_number', NEW.batch_number, 'expiry_date', NEW.expiry_date, 'drap_serial', NEW.drap_serial, 'is_foc', NEW.is_foc, 'batch_status', NEW.batch_status, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa, 'mrp_per_ea_paisa', NEW.mrp_per_ea_paisa, 'initial_ea', NEW.initial_ea, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_stock_movements AFTER INSERT ON stock_movements WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'stock_movements', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'chain_seq', NEW.chain_seq, 'batch_id', NEW.batch_id, 'medicine_id', NEW.medicine_id, 'movement_type', NEW.movement_type, 'qty_ea', NEW.qty_ea, 'ref_type', NEW.ref_type, 'ref_number', NEW.ref_number, 'user_id', NEW.user_id, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_batch_recalls AFTER INSERT ON batch_recalls WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'batch_recalls', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'recall_ref', NEW.recall_ref, 'medicine_id', NEW.medicine_id, 'batch_number', NEW.batch_number, 'reason', NEW.reason, 'created_by', NEW.created_by, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_batch_recalls AFTER UPDATE OF recall_ref, medicine_id, batch_number, reason, created_by, created_at ON batch_recalls WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'batch_recalls', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'recall_ref', NEW.recall_ref, 'medicine_id', NEW.medicine_id, 'batch_number', NEW.batch_number, 'reason', NEW.reason, 'created_by', NEW.created_by, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_supplier_returns AFTER INSERT ON supplier_returns WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'supplier_returns', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'gate_pass_number', NEW.gate_pass_number, 'counter_id', NEW.counter_id, 'grn_id', NEW.grn_id, 'supplier_id', NEW.supplier_id, 'total_paid_cost_paisa', NEW.total_paid_cost_paisa, 'created_by', NEW.created_by, 'items_digest', NEW.items_digest, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_supplier_return_items AFTER INSERT ON supplier_return_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'supplier_return_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'return_id', NEW.return_id, 'batch_id', NEW.batch_id, 'medicine_id', NEW.medicine_id, 'is_foc', NEW.is_foc, 'returned_ea', NEW.returned_ea, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_supplier_claim_settlements AFTER INSERT ON supplier_claim_settlements WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'supplier_claim_settlements', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'return_id', NEW.return_id, 'counter_id', NEW.counter_id, 'settlement_type', NEW.settlement_type, 'credit_amount_paisa', NEW.credit_amount_paisa, 'replacement_grn_id', NEW.replacement_grn_id, 'settled_by', NEW.settled_by, 'notes', NEW.notes, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_stock_writeoffs AFTER INSERT ON stock_writeoffs WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'stock_writeoffs', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'writeoff_number', NEW.writeoff_number, 'counter_id', NEW.counter_id, 'batch_id', NEW.batch_id, 'medicine_id', NEW.medicine_id, 'qty_ea', NEW.qty_ea, 'cost_value_paisa', NEW.cost_value_paisa, 'reason', NEW.reason, 'approved_by_owner_id', NEW.approved_by_owner_id, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_cycle_counts AFTER INSERT ON cycle_counts WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'cycle_counts', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'count_number', NEW.count_number, 'counter_id', NEW.counter_id, 'status', NEW.status, 'counted_by', NEW.counted_by, 'approved_by_owner_id', NEW.approved_by_owner_id, 'created_at', NEW.created_at, 'completed_at', NEW.completed_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_cycle_counts AFTER UPDATE OF count_number, counter_id, status, counted_by, approved_by_owner_id, created_at, completed_at ON cycle_counts WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'cycle_counts', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'count_number', NEW.count_number, 'counter_id', NEW.counter_id, 'status', NEW.status, 'counted_by', NEW.counted_by, 'approved_by_owner_id', NEW.approved_by_owner_id, 'created_at', NEW.created_at, 'completed_at', NEW.completed_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_cycle_count_items AFTER INSERT ON cycle_count_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'cycle_count_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'cycle_count_id', NEW.cycle_count_id, 'batch_id', NEW.batch_id, 'medicine_id', NEW.medicine_id, 'system_ea', NEW.system_ea, 'physical_counted_ea', NEW.physical_counted_ea), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_cycle_count_items AFTER UPDATE OF cycle_count_id, batch_id, medicine_id, system_ea, physical_counted_ea ON cycle_count_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'cycle_count_items', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'cycle_count_id', NEW.cycle_count_id, 'batch_id', NEW.batch_id, 'medicine_id', NEW.medicine_id, 'system_ea', NEW.system_ea, 'physical_counted_ea', NEW.physical_counted_ea), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_shifts AFTER INSERT ON shifts WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'shifts', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'cashier_id', NEW.cashier_id, 'opened_at', NEW.opened_at, 'closed_at', NEW.closed_at, 'status', NEW.status, 'opening_float_paisa', NEW.opening_float_paisa, 'cash_denominations_json', NEW.cash_denominations_json, 'declared_cash_paisa', NEW.declared_cash_paisa, 'declared_credit_paisa', NEW.declared_credit_paisa, 'declared_expenses_paisa', NEW.declared_expenses_paisa, 'declared_card_paisa', NEW.declared_card_paisa, 'declared_bank_online_paisa', NEW.declared_bank_online_paisa, 'expected_cash_paisa', NEW.expected_cash_paisa, 'expected_credit_paisa', NEW.expected_credit_paisa, 'expected_card_paisa', NEW.expected_card_paisa, 'expected_bank_online_paisa', NEW.expected_bank_online_paisa, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_shifts AFTER UPDATE OF counter_id, cashier_id, opened_at, closed_at, status, opening_float_paisa, cash_denominations_json, declared_cash_paisa, declared_credit_paisa, declared_expenses_paisa, declared_card_paisa, declared_bank_online_paisa, expected_cash_paisa, expected_credit_paisa, expected_card_paisa, expected_bank_online_paisa, chain_seq, prev_hash, row_hash ON shifts WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'shifts', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'cashier_id', NEW.cashier_id, 'opened_at', NEW.opened_at, 'closed_at', NEW.closed_at, 'status', NEW.status, 'opening_float_paisa', NEW.opening_float_paisa, 'cash_denominations_json', NEW.cash_denominations_json, 'declared_cash_paisa', NEW.declared_cash_paisa, 'declared_credit_paisa', NEW.declared_credit_paisa, 'declared_expenses_paisa', NEW.declared_expenses_paisa, 'declared_card_paisa', NEW.declared_card_paisa, 'declared_bank_online_paisa', NEW.declared_bank_online_paisa, 'expected_cash_paisa', NEW.expected_cash_paisa, 'expected_credit_paisa', NEW.expected_credit_paisa, 'expected_card_paisa', NEW.expected_card_paisa, 'expected_bank_online_paisa', NEW.expected_bank_online_paisa, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_sales_invoices AFTER INSERT ON sales_invoices WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'sales_invoices', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'invoice_number', NEW.invoice_number, 'counter_id', NEW.counter_id, 'shift_id', NEW.shift_id, 'cashier_id', NEW.cashier_id, 'customer_id', NEW.customer_id, 'payment_mode', NEW.payment_mode, 'subtotal_paisa', NEW.subtotal_paisa, 'discount_total_paisa', NEW.discount_total_paisa, 'tax_total_paisa', NEW.tax_total_paisa, 'rounding_diff_paisa', NEW.rounding_diff_paisa, 'grand_total_paisa', NEW.grand_total_paisa, 'fbr_status', NEW.fbr_status, 'fbr_invoice_no', NEW.fbr_invoice_no, 'offline_qr_payload', NEW.offline_qr_payload, 'items_digest', NEW.items_digest, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_sales_invoices AFTER UPDATE OF invoice_number, counter_id, shift_id, cashier_id, customer_id, payment_mode, subtotal_paisa, discount_total_paisa, tax_total_paisa, rounding_diff_paisa, grand_total_paisa, fbr_status, fbr_invoice_no, offline_qr_payload, items_digest, chain_seq, prev_hash, row_hash, created_at ON sales_invoices WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'sales_invoices', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'invoice_number', NEW.invoice_number, 'counter_id', NEW.counter_id, 'shift_id', NEW.shift_id, 'cashier_id', NEW.cashier_id, 'customer_id', NEW.customer_id, 'payment_mode', NEW.payment_mode, 'subtotal_paisa', NEW.subtotal_paisa, 'discount_total_paisa', NEW.discount_total_paisa, 'tax_total_paisa', NEW.tax_total_paisa, 'rounding_diff_paisa', NEW.rounding_diff_paisa, 'grand_total_paisa', NEW.grand_total_paisa, 'fbr_status', NEW.fbr_status, 'fbr_invoice_no', NEW.fbr_invoice_no, 'offline_qr_payload', NEW.offline_qr_payload, 'items_digest', NEW.items_digest, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_invoice_payments AFTER INSERT ON invoice_payments WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'invoice_payments', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'channel', NEW.channel, 'amount_paisa', NEW.amount_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_sales_items AFTER INSERT ON sales_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'sales_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'medicine_id', NEW.medicine_id, 'batch_id', NEW.batch_id, 'is_foc', NEW.is_foc, 'sold_ea', NEW.sold_ea, 'dose_pattern', NEW.dose_pattern, 'duration_code', NEW.duration_code, 'days_supply', NEW.days_supply, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa, 'mrp_per_ea_paisa', NEW.mrp_per_ea_paisa, 'discount_rule_id', NEW.discount_rule_id, 'discount_bp', NEW.discount_bp, 'discount_paisa', NEW.discount_paisa, 'tax_bp', NEW.tax_bp, 'tax_paisa', NEW.tax_paisa, 'tax_included_paisa', NEW.tax_included_paisa, 'line_total_paisa', NEW.line_total_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_sales_items AFTER UPDATE OF invoice_id, medicine_id, batch_id, is_foc, sold_ea, dose_pattern, duration_code, days_supply, cost_per_ea_paisa, mrp_per_ea_paisa, discount_rule_id, discount_bp, discount_paisa, tax_bp, tax_paisa, tax_included_paisa, line_total_paisa ON sales_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'sales_items', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'medicine_id', NEW.medicine_id, 'batch_id', NEW.batch_id, 'is_foc', NEW.is_foc, 'sold_ea', NEW.sold_ea, 'dose_pattern', NEW.dose_pattern, 'duration_code', NEW.duration_code, 'days_supply', NEW.days_supply, 'cost_per_ea_paisa', NEW.cost_per_ea_paisa, 'mrp_per_ea_paisa', NEW.mrp_per_ea_paisa, 'discount_rule_id', NEW.discount_rule_id, 'discount_bp', NEW.discount_bp, 'discount_paisa', NEW.discount_paisa, 'tax_bp', NEW.tax_bp, 'tax_paisa', NEW.tax_paisa, 'tax_included_paisa', NEW.tax_included_paisa, 'line_total_paisa', NEW.line_total_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_patient_refill_schedules AFTER INSERT ON patient_refill_schedules WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'patient_refill_schedules', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'patient_name', NEW.patient_name, 'patient_phone', NEW.patient_phone, 'medicine_id', NEW.medicine_id, 'days_supply', NEW.days_supply, 'next_refill_date', NEW.next_refill_date, 'reminded_at', NEW.reminded_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_patient_refill_schedules AFTER UPDATE OF invoice_id, patient_name, patient_phone, medicine_id, days_supply, next_refill_date, reminded_at ON patient_refill_schedules WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'patient_refill_schedules', NEW.id, 'UPDATE', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'patient_name', NEW.patient_name, 'patient_phone', NEW.patient_phone, 'medicine_id', NEW.medicine_id, 'days_supply', NEW.days_supply, 'next_refill_date', NEW.next_refill_date, 'reminded_at', NEW.reminded_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_narcotics_register AFTER INSERT ON narcotics_register WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'narcotics_register', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'chain_seq', NEW.chain_seq, 'entry_type', NEW.entry_type, 'medicine_id', NEW.medicine_id, 'batch_id', NEW.batch_id, 'qty_in_ea', NEW.qty_in_ea, 'qty_out_ea', NEW.qty_out_ea, 'ref_number', NEW.ref_number, 'patient_name', NEW.patient_name, 'patient_id_phone', NEW.patient_id_phone, 'doctor_name', NEW.doctor_name, 'prescription_ref', NEW.prescription_ref, 'created_by', NEW.created_by, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_customer_returns AFTER INSERT ON customer_returns WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'customer_returns', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'return_number', NEW.return_number, 'counter_id', NEW.counter_id, 'shift_id', NEW.shift_id, 'original_invoice_id', NEW.original_invoice_id, 'refund_mode', NEW.refund_mode, 'refund_amount_paisa', NEW.refund_amount_paisa, 'processed_by', NEW.processed_by, 'approved_by', NEW.approved_by, 'items_digest', NEW.items_digest, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_customer_return_items AFTER INSERT ON customer_return_items WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'customer_return_items', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'return_id', NEW.return_id, 'sales_item_id', NEW.sales_item_id, 'batch_id', NEW.batch_id, 'returned_ea', NEW.returned_ea, 'refund_line_total_paisa', NEW.refund_line_total_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_ledger_vouchers AFTER INSERT ON ledger_vouchers WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'ledger_vouchers', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'voucher_number', NEW.voucher_number, 'counter_id', NEW.counter_id, 'shift_id', NEW.shift_id, 'voucher_type', NEW.voucher_type, 'party_id', NEW.party_id, 'expense_category', NEW.expense_category, 'payment_channel', NEW.payment_channel, 'amount_paisa', NEW.amount_paisa, 'notes', NEW.notes, 'created_by', NEW.created_by, 'chain_seq', NEW.chain_seq, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_party_ledger_entries AFTER INSERT ON party_ledger_entries WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'party_ledger_entries', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'chain_seq', NEW.chain_seq, 'party_type', NEW.party_type, 'party_id', NEW.party_id, 'ref_type', NEW.ref_type, 'ref_number', NEW.ref_number, 'debit_paisa', NEW.debit_paisa, 'credit_paisa', NEW.credit_paisa, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_supplier_payment_allocations AFTER INSERT ON supplier_payment_allocations WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'supplier_payment_allocations', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'voucher_id', NEW.voucher_id, 'grn_id', NEW.grn_id, 'amount_paisa', NEW.amount_paisa), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_receipt_reprints AFTER INSERT ON receipt_reprints WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'receipt_reprints', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'invoice_id', NEW.invoice_id, 'counter_id', NEW.counter_id, 'printed_by', NEW.printed_by, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_chain_anchors AFTER INSERT ON chain_anchors WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'chain_anchors', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'table_name', NEW.table_name, 'chain_seq', NEW.chain_seq, 'row_hash', NEW.row_hash, 'anchored_for', NEW.anchored_for, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_ins_audit_log AFTER INSERT ON audit_log WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'audit_log', NEW.id, 'INSERT', 1, json_object('id', NEW.id, 'counter_id', NEW.counter_id, 'chain_seq', NEW.chain_seq, 'event_type', NEW.event_type, 'user_id', NEW.user_id, 'reference_code', NEW.reference_code, 'details', NEW.details, 'prev_hash', NEW.prev_hash, 'row_hash', NEW.row_hash, 'created_at', NEW.created_at), datetime('now'));
END;
CREATE TRIGGER IF NOT EXISTS lan_upd_app_settings AFTER UPDATE OF pharmacy_name, pharmacy_address, pharmacy_phone, drap_license_no, ntn_strn, drap_2d_enabled, fbr_pos_enabled, srb_tax_enabled, default_tax_bp, tax_inclusive, timezone, receipt_header, receipt_footer, receipt_language ON app_settings WHEN (SELECT lan_enabled FROM lan_local WHERE id = 1) = 1 AND (SELECT applying FROM lan_local WHERE id = 1) = 0 BEGIN
    INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, created_at)
    VALUES ((SELECT self_counter_id FROM lan_local WHERE id = 1), 'app_settings', 1, 'UPDATE', 1, json_object('pharmacy_name', NEW.pharmacy_name, 'pharmacy_address', NEW.pharmacy_address, 'pharmacy_phone', NEW.pharmacy_phone, 'drap_license_no', NEW.drap_license_no, 'ntn_strn', NEW.ntn_strn, 'drap_2d_enabled', NEW.drap_2d_enabled, 'fbr_pos_enabled', NEW.fbr_pos_enabled, 'srb_tax_enabled', NEW.srb_tax_enabled, 'default_tax_bp', NEW.default_tax_bp, 'tax_inclusive', NEW.tax_inclusive, 'timezone', NEW.timezone, 'receipt_header', NEW.receipt_header, 'receipt_footer', NEW.receipt_footer, 'receipt_language', NEW.receipt_language), datetime('now'));
END;
INSERT OR IGNORE INTO schema_migrations(version, description) VALUES ('5.2.2', 'Stage 6: LAN sync capture');
