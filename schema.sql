-- ============================================================================
-- TREZQORA schema.sql v5.2.0
-- NOTE v5.2: every created_at / opened_at / closed_at on chained rows MUST be supplied by Rust (UTC); DEFAULT datetime('now') is a fallback for non-chained rows only.
-- Rules: money = INTEGER paisa (1 PKR = 100 paisa), percentages = INTEGER basis points (1% = 100 bp),
--        timestamps = UTC 'YYYY-MM-DD HH:MM:SS', dates = 'YYYY-MM-DD', quantities = INTEGER EA.
--        Transactional IDs are allocated by Rust: id = ((counter_no - 1) << 40) | local_seq (counter 1 = plain small ids).
--        Chained tables carry counter_id + chain_seq + prev_hash + row_hash (HMAC-SHA256, see Blueprint Section 1.4).
-- ============================================================================
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL; -- v5.2: no lost commits on power loss
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA mmap_size = 268435456;
PRAGMA cache_size = -64000;

-- 0. Schema versioning (every later stage adds numbered migrations; never edit applied ones)
CREATE TABLE IF NOT EXISTS schema_migrations (
    version TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);
INSERT OR IGNORE INTO schema_migrations(version, description) VALUES ('5.2.0', 'Baseline schema v5.2');

-- 1. System settings, compliance toggles, hardware/receipt setup, 4-layer backup config
CREATE TABLE IF NOT EXISTS app_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    pharmacy_name TEXT NOT NULL,
    pharmacy_address TEXT NOT NULL DEFAULT '',
    pharmacy_phone TEXT NOT NULL DEFAULT '',
    drap_license_no TEXT NOT NULL DEFAULT '',
    ntn_strn TEXT NOT NULL DEFAULT '',
    drap_2d_enabled INTEGER NOT NULL DEFAULT 0 CHECK (drap_2d_enabled IN (0,1)),
    fbr_pos_enabled INTEGER NOT NULL DEFAULT 0 CHECK (fbr_pos_enabled IN (0,1)),
    fbr_pos_id TEXT NOT NULL DEFAULT '',
    srb_tax_enabled INTEGER NOT NULL DEFAULT 0 CHECK (srb_tax_enabled IN (0,1)),
    default_tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (default_tax_bp BETWEEN 0 AND 10000),
    tax_inclusive INTEGER NOT NULL DEFAULT 1 CHECK (tax_inclusive IN (0,1)), -- 1 = MRP already includes tax: Rust stores tax_paisa = 0 and tax_included_paisa informational
    timezone TEXT NOT NULL DEFAULT 'Asia/Karachi', -- IANA zone; FEFO/expiry/day reports use the local date
    printer_name TEXT NOT NULL DEFAULT '',
    printer_connection TEXT NOT NULL DEFAULT 'USB' CHECK (printer_connection IN ('USB', 'COM', 'NETWORK')),
    printer_address TEXT NOT NULL DEFAULT '',
    paper_width_mm INTEGER NOT NULL DEFAULT 80 CHECK (paper_width_mm IN (58, 80)),
    receipt_header TEXT NOT NULL DEFAULT '',
    receipt_footer TEXT NOT NULL DEFAULT '',
    receipt_language TEXT NOT NULL DEFAULT 'EN_ROMAN_UR' CHECK (receipt_language IN ('EN', 'EN_ROMAN_UR')),
    backup_local_dir TEXT NOT NULL DEFAULT '', -- '' = runtime fallback %LOCALAPPDATA%\TREZQORA\Backups
    backup_usb_drive TEXT NOT NULL DEFAULT '',
    backup_sync_folder TEXT NOT NULL DEFAULT '',
    cloud_backup_enabled INTEGER NOT NULL DEFAULT 0 CHECK (cloud_backup_enabled IN (0,1)),
    cloud_credentials_enc BLOB, -- AES-256-GCM, key = HKDF(db_key, "TREZQORA_CLOUD_CRED_V1")
    is_initialized INTEGER NOT NULL DEFAULT 0 CHECK (is_initialized IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
-- (v5.2.8, migration src-tauri/core/migrations/0009_supplier_return_pin_limit.sql, adds app_settings.supplier_return_pin_above_paisa:
--  F4 Owner PIN limit for a non-Owner's supplier return, integer paisa, default 500000 = Rs 5,000, this counter only.)
-- (v5.2.10, migration src-tauri/core/migrations/0011_near_expiry_block.sql, adds app_settings.block_near_expiry_sale:
--  EA-24 optional block of sales with 30 days or less to expiry, default 0 = OFF, Owner + Owner PIN, this counter only.)

-- 2. Offline hardware-locked license & anti-clock-tamper state
CREATE TABLE IF NOT EXISTS license_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    machine_id TEXT NOT NULL,
    license_key_b64 TEXT NOT NULL,
    plan_tier TEXT NOT NULL CHECK (plan_tier IN ('TRIAL_7D', 'SINGLE', 'PRO')),
    max_counters INTEGER NOT NULL DEFAULT 1 CHECK (max_counters >= 1),
    expiry_date TEXT NOT NULL,                 -- YYYY-MM-DD
    highest_tx_timestamp TEXT NOT NULL,        -- UTC, monotonic highest business timestamp
    last_verified_timestamp TEXT NOT NULL,     -- UTC, last boot/check wall-clock
    clock_state TEXT NOT NULL DEFAULT 'OK' CHECK (clock_state IN ('OK', 'WARNING', 'LOCKED')),
    lock_state TEXT NOT NULL DEFAULT 'NONE' CHECK (lock_state IN ('NONE', 'CLOCK_TAMPER', 'HARDWARE_MISMATCH'))
);

-- 3. Users, PIN security & granular cashier permissions (single source of truth for Owner & Staff)
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    full_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('OWNER', 'CASHIER')),
    pin_hash TEXT NOT NULL, -- argon2id
    entity_version INTEGER NOT NULL DEFAULT 1,
    permissions_json TEXT NOT NULL DEFAULT '{"pos_sale":true,"pos_return":false,"tm_grn":false,"tm_supplier_return":false,"tp_create_po":false,"ti_view_stock":false,"tf_khata_recovery":false,"tx_view_sales":false}'
        CHECK (json_valid(permissions_json)),
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    lockout_level INTEGER NOT NULL DEFAULT 0 CHECK (lockout_level >= 0), -- 0:none 1:1min 2:5min 3:15min 4+:60min; reset on successful login
    locked_until TEXT,           -- UTC, NULL = not locked
    last_login_at TEXT,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 4. Counter registry (single PC = exactly one row 'C1'), document sequences, LAN sync
CREATE TABLE IF NOT EXISTS counters (
    id INTEGER PRIMARY KEY,                    -- counter_no (1 = primary)
    counter_code TEXT NOT NULL UNIQUE,         -- 'C1', 'C2' ...
    machine_id TEXT NOT NULL UNIQUE,
    counter_name TEXT NOT NULL,
    ip_address TEXT NOT NULL DEFAULT '',
    port INTEGER NOT NULL DEFAULT 0,
    is_primary INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0,1)),
    shared_secret_enc BLOB,                    -- LAN pairing secret, AES-256-GCM wrapped
    paired_at TEXT,
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_one_primary ON counters(is_primary) WHERE is_primary = 1;

CREATE TABLE IF NOT EXISTS doc_sequences (
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    doc_type TEXT NOT NULL, -- 'INV','RET-INV','GRN','RET-GP','WO','CRV','SPV','EXP','HOLD','CNT','PO','CUST','SUP','MED','KIT'
    next_seq INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (counter_id, doc_type)
);

CREATE TABLE IF NOT EXISTS lan_sync_outbox (
    id INTEGER PRIMARY KEY,
    origin_counter_id INTEGER NOT NULL REFERENCES counters(id),
    entity_table TEXT NOT NULL,
    entity_id INTEGER NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('INSERT', 'UPDATE')),
    entity_version INTEGER NOT NULL DEFAULT 1, -- UPDATE only for primary-authored master data; higher version wins, primary wins ties
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS lan_sync_ack (
    outbox_id INTEGER NOT NULL REFERENCES lan_sync_outbox(id) ON DELETE CASCADE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    acked_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (outbox_id, counter_id)
);

-- 5. Suppliers & credit customers (Khata). Balances are caches rebuilt from party_ledger_entries.
CREATE TABLE IF NOT EXISTS suppliers (
    id INTEGER PRIMARY KEY,
    supplier_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL UNIQUE,
    whatsapp_phone TEXT NOT NULL DEFAULT '',
    address TEXT NOT NULL DEFAULT '',
    current_balance_paisa INTEGER NOT NULL DEFAULT 0, -- payable (+)
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
INSERT OR IGNORE INTO suppliers(supplier_code, name) VALUES ('SYS-OPENING', 'Opening Stock (System)');

CREATE TABLE IF NOT EXISTS customers (
    id INTEGER PRIMARY KEY,
    customer_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    phone TEXT NOT NULL UNIQUE,
    cnic TEXT NOT NULL DEFAULT '',
    credit_limit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_limit_paisa >= 0),
    current_balance_paisa INTEGER NOT NULL DEFAULT 0, -- receivable (+)
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 6. Medicine master (UOM = EA). dedup_signature = normalized brand|formula|strength|dosage_form|pack_label|strips_per_box|ea_per_strip
CREATE TABLE IF NOT EXISTS medicines (
    id INTEGER PRIMARY KEY,
    product_code TEXT NOT NULL UNIQUE,
    brand_name TEXT NOT NULL,
    generic_formula TEXT NOT NULL,
    strength TEXT NOT NULL DEFAULT '',
    manufacturer TEXT NOT NULL DEFAULT '',
    dosage_form TEXT NOT NULL DEFAULT 'TABLET' CHECK (dosage_form IN ('TABLET', 'CAPSULE', 'SYRUP', 'INJECTION_VIAL', 'INJECTION_AMP', 'DRIP_IV', 'DROPS', 'CREAM_GEL', 'INHALER', 'SURGICAL', 'GENERAL')),
    storage_temp TEXT NOT NULL DEFAULT 'ROOM_15_25C' CHECK (storage_temp IN ('ROOM_15_25C', 'COOL_8_15C', 'FRIDGE_2_8C', 'FREEZER_MINUS_20C')),
    pack_label TEXT NOT NULL DEFAULT '1x10',
    dedup_signature TEXT NOT NULL UNIQUE,
    strips_per_box INTEGER NOT NULL DEFAULT 1 CHECK (strips_per_box >= 1),
    ea_per_strip INTEGER NOT NULL DEFAULT 1 CHECK (ea_per_strip >= 1),
    ea_per_box INTEGER GENERATED ALWAYS AS (strips_per_box * ea_per_strip) STORED,
    ml_per_bottle INTEGER NOT NULL DEFAULT 0 CHECK (ml_per_bottle >= 0),
    rack_location TEXT NOT NULL DEFAULT '',
    default_supplier_id INTEGER REFERENCES suppliers(id),
    min_stock_ea INTEGER NOT NULL DEFAULT 20 CHECK (min_stock_ea >= 0),
    tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (tax_bp BETWEEN 0 AND 10000),
    is_controlled_drug INTEGER NOT NULL DEFAULT 0 CHECK (is_controlled_drug IN (0,1)),
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (dosage_form NOT IN ('SYRUP', 'DROPS') OR ml_per_bottle > 0)
);

CREATE TABLE IF NOT EXISTS medicine_barcodes (
    id INTEGER PRIMARY KEY,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id) ON DELETE CASCADE,
    barcode TEXT NOT NULL UNIQUE,
    pack_multiplier_ea INTEGER NOT NULL DEFAULT 1 CHECK (pack_multiplier_ea >= 1),
    label TEXT NOT NULL DEFAULT 'UNIT'
);

CREATE VIRTUAL TABLE IF NOT EXISTS medicines_fts USING fts5(
    product_code, brand_name, generic_formula, manufacturer, rack_location,
    content='medicines', content_rowid='id', prefix='2 3 4'
);

CREATE TRIGGER IF NOT EXISTS medicines_ai AFTER INSERT ON medicines BEGIN
    INSERT INTO medicines_fts(rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES (new.id, new.product_code, new.brand_name, new.generic_formula, new.manufacturer, new.rack_location);
END;

CREATE TRIGGER IF NOT EXISTS medicines_au AFTER UPDATE OF product_code, brand_name, generic_formula, manufacturer, rack_location ON medicines BEGIN
    INSERT INTO medicines_fts(medicines_fts, rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES ('delete', old.id, old.product_code, old.brand_name, old.generic_formula, old.manufacturer, old.rack_location);
    INSERT INTO medicines_fts(rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES (new.id, new.product_code, new.brand_name, new.generic_formula, new.manufacturer, new.rack_location);
END;

CREATE TRIGGER IF NOT EXISTS medicines_ad AFTER DELETE ON medicines BEGIN
    INSERT INTO medicines_fts(medicines_fts, rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES ('delete', old.id, old.product_code, old.brand_name, old.generic_formula, old.manufacturer, old.rack_location);
END;

-- 7. Owner discount matrix. Precedence: ITEM > BRAND > CATEGORY (most specific wins, no stacking).
CREATE TABLE IF NOT EXISTS discount_rules (
    id INTEGER PRIMARY KEY,
    scope_type TEXT NOT NULL CHECK (scope_type IN ('ITEM', 'BRAND', 'CATEGORY')),
    medicine_id INTEGER REFERENCES medicines(id) ON DELETE CASCADE,
    target_value TEXT NOT NULL DEFAULT '', -- manufacturer (BRAND) or dosage_form (CATEGORY)
    discount_bp INTEGER NOT NULL CHECK (discount_bp BETWEEN 0 AND 10000),
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    updated_by INTEGER NOT NULL REFERENCES users(id),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (
        (scope_type = 'ITEM' AND medicine_id IS NOT NULL AND target_value = '') OR
        (scope_type IN ('BRAND', 'CATEGORY') AND medicine_id IS NULL AND target_value <> '')
    )
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_discount_scope ON discount_rules(scope_type, COALESCE(medicine_id, 0), target_value);

-- 8. Salt interactions (lowercase, salt_a < salt_b) & quick-kits
CREATE TABLE IF NOT EXISTS salt_interactions (
    id INTEGER PRIMARY KEY,
    salt_a TEXT NOT NULL,
    salt_b TEXT NOT NULL,
    severity TEXT NOT NULL DEFAULT 'MODERATE' CHECK (severity IN ('MODERATE', 'SEVERE')),
    warning_note TEXT NOT NULL,
    CHECK (salt_a = lower(salt_a) AND salt_b = lower(salt_b) AND salt_a < salt_b),
    UNIQUE (salt_a, salt_b)
);

CREATE TABLE IF NOT EXISTS prescription_kits (
    id INTEGER PRIMARY KEY,
    kit_code TEXT NOT NULL UNIQUE,
    kit_name TEXT NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

CREATE TABLE IF NOT EXISTS prescription_kit_items (
    id INTEGER PRIMARY KEY,
    kit_id INTEGER NOT NULL REFERENCES prescription_kits(id) ON DELETE CASCADE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    qty_ea INTEGER NOT NULL CHECK (qty_ea > 0),
    UNIQUE (kit_id, medicine_id)
);

-- 9. Purchase orders
CREATE TABLE IF NOT EXISTS purchase_orders (
    id INTEGER PRIMARY KEY,
    po_number TEXT NOT NULL UNIQUE,
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    po_type TEXT NOT NULL CHECK (po_type IN ('MANUAL', 'AUTO_VELOCITY', 'URGENT_AUTO', 'OPENING_IMPORT')),
    status TEXT NOT NULL CHECK (status IN ('DRAFT', 'AUTO_DRAFT', 'APPROVED_SENT', 'PARTIAL', 'COMPLETED_LOCKED', 'CANCELLED')),
    created_by INTEGER NOT NULL REFERENCES users(id),
    approved_by INTEGER REFERENCES users(id),
    approved_at TEXT,
    pdf_path TEXT NOT NULL DEFAULT '',
    cancel_reason TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (status IN ('DRAFT', 'AUTO_DRAFT', 'CANCELLED') OR approved_by IS NOT NULL)
);

CREATE TABLE IF NOT EXISTS po_items (
    id INTEGER PRIMARY KEY,
    po_id INTEGER NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    ordered_ea INTEGER NOT NULL CHECK (ordered_ea > 0),
    expected_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (expected_foc_ea >= 0),
    received_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_ea >= 0 AND received_ea <= ordered_ea),
    received_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_foc_ea >= 0),
    expected_cost_per_ea_paisa INTEGER NOT NULL DEFAULT 0 CHECK (expected_cost_per_ea_paisa >= 0),
    UNIQUE (po_id, medicine_id)
);

-- 10. Goods receipt (header chained; lines covered by items_digest)
CREATE TABLE IF NOT EXISTS grns (
    id INTEGER PRIMARY KEY,
    grn_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    po_id INTEGER NOT NULL REFERENCES purchase_orders(id),
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    supplier_invoice_no TEXT NOT NULL DEFAULT '',
    total_cost_paisa INTEGER NOT NULL DEFAULT 0 CHECK (total_cost_paisa >= 0),
    received_by INTEGER NOT NULL REFERENCES users(id),
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS grn_items (
    id INTEGER PRIMARY KEY,
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    po_item_id INTEGER NOT NULL REFERENCES po_items(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_number TEXT NOT NULL,
    expiry_date TEXT NOT NULL CHECK (expiry_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'), -- MM/YY input stored as last day of month
    drap_serial TEXT NOT NULL DEFAULT '',
    received_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_ea >= 0),
    received_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_foc_ea >= 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    CHECK (received_ea + received_foc_ea > 0)
);

-- 11. Stock batches (cache of movements). One GRN line yields up to two batches: paid and [FOC].
CREATE TABLE IF NOT EXISTS stock_batches (
    id INTEGER PRIMARY KEY,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    grn_item_id INTEGER REFERENCES grn_items(id),
    po_item_id INTEGER REFERENCES po_items(id),
    batch_number TEXT NOT NULL,
    expiry_date TEXT NOT NULL CHECK (expiry_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    drap_serial TEXT NOT NULL DEFAULT '',
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    batch_status TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (batch_status IN ('ACTIVE', 'QUARANTINE', 'RECALLED', 'EXPIRED_BLOCKED')),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    initial_ea INTEGER NOT NULL CHECK (initial_ea > 0),
    remaining_ea INTEGER NOT NULL, -- cache = SUM(stock_movements.qty_ea); local posts enforce >= 0, LAN merge may expose negatives -> v_stock_discrepancies
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (grn_item_id, is_foc)
);
CREATE INDEX IF NOT EXISTS idx_batches_fefo ON stock_batches(medicine_id, expiry_date, id) WHERE remaining_ea > 0 AND batch_status = 'ACTIVE';

-- Append-only stock event log (LAN-safe: counters only ever append their own movements)
CREATE TABLE IF NOT EXISTS stock_movements (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    movement_type TEXT NOT NULL CHECK (movement_type IN ('GRN_IN', 'OPENING_IN', 'SALE_OUT', 'CUSTOMER_RETURN_IN', 'SUPPLIER_RETURN_OUT', 'WRITEOFF_OUT', 'COUNT_ADJUST')),
    qty_ea INTEGER NOT NULL CHECK (qty_ea <> 0), -- signed delta
    ref_type TEXT NOT NULL,
    ref_number TEXT NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users(id),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_movements_batch ON stock_movements(batch_id);

-- DRAP batch recalls (marks matching stock_batches as RECALLED; sale of recalled batches is blocked)
CREATE TABLE IF NOT EXISTS batch_recalls (
    id INTEGER PRIMARY KEY,
    recall_ref TEXT NOT NULL UNIQUE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_number TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_by INTEGER NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 12. Supplier returns (RET-GP). Claim state lives in supplier_claim_settlements (immutable returns).
CREATE TABLE IF NOT EXISTS supplier_returns (
    id INTEGER PRIMARY KEY,
    gate_pass_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    total_paid_cost_paisa INTEGER NOT NULL DEFAULT 0 CHECK (total_paid_cost_paisa >= 0),
    created_by INTEGER NOT NULL REFERENCES users(id),
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS supplier_return_items (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL REFERENCES supplier_returns(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    returned_ea INTEGER NOT NULL CHECK (returned_ea > 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0)
);

CREATE TABLE IF NOT EXISTS supplier_claim_settlements (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL UNIQUE REFERENCES supplier_returns(id),
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    settlement_type TEXT NOT NULL CHECK (settlement_type IN ('CREDIT_NOTE', 'REPLACEMENT')),
    credit_amount_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_amount_paisa >= 0),
    replacement_grn_id INTEGER REFERENCES grns(id),
    settled_by INTEGER NOT NULL REFERENCES users(id),
    notes TEXT NOT NULL DEFAULT '',
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (settlement_type = 'REPLACEMENT' OR credit_amount_paisa > 0),
    UNIQUE (counter_id, chain_seq)
);

-- Stock write-offs (Owner PIN + reason) & blind cycle counts
CREATE TABLE IF NOT EXISTS stock_writeoffs (
    id INTEGER PRIMARY KEY,
    writeoff_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    qty_ea INTEGER NOT NULL CHECK (qty_ea > 0),
    cost_value_paisa INTEGER NOT NULL CHECK (cost_value_paisa >= 0),
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    approved_by_owner_id INTEGER NOT NULL REFERENCES users(id),
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS cycle_counts (
    id INTEGER PRIMARY KEY,
    count_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    status TEXT NOT NULL DEFAULT 'IN_PROGRESS' CHECK (status IN ('IN_PROGRESS', 'COMPLETED_LOCKED')),
    counted_by INTEGER NOT NULL REFERENCES users(id),
    approved_by_owner_id INTEGER REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    completed_at TEXT,
    CHECK (status = 'IN_PROGRESS' OR (approved_by_owner_id IS NOT NULL AND completed_at IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS cycle_count_items (
    id INTEGER PRIMARY KEY,
    cycle_count_id INTEGER NOT NULL REFERENCES cycle_counts(id) ON DELETE CASCADE,
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    system_ea INTEGER NOT NULL,
    physical_counted_ea INTEGER CHECK (physical_counted_ea IS NULL OR physical_counted_ea >= 0),
    variance_ea INTEGER GENERATED ALWAYS AS (COALESCE(physical_counted_ea, 0) - system_ea) STORED,
    UNIQUE (cycle_count_id, batch_id)
);

-- 13. Shifts (5-channel blind closing). Hash fields are NULL while OPEN and set at close.
-- expected_cash = opening_float + cash invoices + split cash + CRV cash - cash refunds - cash expenses - cash SPV (computed by Rust).
CREATE TABLE IF NOT EXISTS shifts (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    opened_at TEXT NOT NULL DEFAULT (datetime('now')),
    closed_at TEXT,
    status TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'CLOSED_LOCKED')),
    opening_float_paisa INTEGER NOT NULL DEFAULT 0 CHECK (opening_float_paisa >= 0),
    cash_denominations_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(cash_denominations_json)),
    declared_cash_paisa INTEGER NOT NULL DEFAULT 0,
    declared_credit_paisa INTEGER NOT NULL DEFAULT 0,
    declared_expenses_paisa INTEGER NOT NULL DEFAULT 0,
    declared_card_paisa INTEGER NOT NULL DEFAULT 0,
    declared_bank_online_paisa INTEGER NOT NULL DEFAULT 0,
    expected_cash_paisa INTEGER NOT NULL DEFAULT 0,
    expected_credit_paisa INTEGER NOT NULL DEFAULT 0,
    expected_card_paisa INTEGER NOT NULL DEFAULT 0,
    expected_bank_online_paisa INTEGER NOT NULL DEFAULT 0,
    chain_seq INTEGER,
    prev_hash TEXT,
    row_hash TEXT,
    CHECK (status = 'OPEN' OR (closed_at IS NOT NULL AND chain_seq IS NOT NULL AND prev_hash IS NOT NULL AND row_hash IS NOT NULL)),
    UNIQUE (counter_id, chain_seq)
);

-- 14. Held bills (F2/F3), sales invoices, payments, items, refills, narcotics register, customer returns
CREATE TABLE IF NOT EXISTS held_bills (
    id INTEGER PRIMARY KEY,
    hold_code TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    customer_id INTEGER REFERENCES customers(id),
    cart_json TEXT NOT NULL CHECK (json_valid(cart_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS sales_invoices (
    id INTEGER PRIMARY KEY,
    invoice_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER NOT NULL REFERENCES shifts(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    customer_id INTEGER REFERENCES customers(id),
    payment_mode TEXT NOT NULL CHECK (payment_mode IN ('CASH', 'CARD', 'BANK_ONLINE', 'CREDIT', 'SPLIT')),
    subtotal_paisa INTEGER NOT NULL,
    discount_total_paisa INTEGER NOT NULL DEFAULT 0 CHECK (discount_total_paisa >= 0),
    tax_total_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_total_paisa >= 0),
    rounding_diff_paisa INTEGER NOT NULL DEFAULT 0,
    grand_total_paisa INTEGER NOT NULL CHECK (grand_total_paisa >= 0),
    fbr_status TEXT NOT NULL DEFAULT 'NOT_REQUIRED' CHECK (fbr_status IN ('NOT_REQUIRED', 'PENDING', 'SUBMITTED', 'FAILED')),
    fbr_invoice_no TEXT NOT NULL DEFAULT '',
    offline_qr_payload TEXT NOT NULL,
    items_digest TEXT NOT NULL, -- covers sales_items + invoice_payments
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (grand_total_paisa = subtotal_paisa - discount_total_paisa + tax_total_paisa + rounding_diff_paisa),
    CHECK (payment_mode <> 'CREDIT' OR customer_id IS NOT NULL), -- SPLIT with a CREDIT leg is validated in Rust
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_invoices_shift ON sales_invoices(shift_id);

CREATE TABLE IF NOT EXISTS invoice_payments (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    channel TEXT NOT NULL CHECK (channel IN ('CASH', 'CARD', 'BANK_ONLINE', 'CREDIT')),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    UNIQUE (invoice_id, channel)
);

CREATE TABLE IF NOT EXISTS sales_items (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    sold_ea INTEGER NOT NULL CHECK (sold_ea > 0),
    returned_ea INTEGER NOT NULL DEFAULT 0 CHECK (returned_ea >= 0 AND returned_ea <= sold_ea), -- mutable, excluded from hash
    dose_pattern TEXT NOT NULL DEFAULT '',
    duration_code TEXT NOT NULL DEFAULT '',
    days_supply INTEGER NOT NULL DEFAULT 0 CHECK (days_supply >= 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    discount_rule_id INTEGER REFERENCES discount_rules(id),
    discount_bp INTEGER NOT NULL DEFAULT 0 CHECK (discount_bp BETWEEN 0 AND 10000),
    discount_paisa INTEGER NOT NULL DEFAULT 0 CHECK (discount_paisa >= 0),
    tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (tax_bp BETWEEN 0 AND 10000),
    tax_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_paisa >= 0), -- tax ADDED on top of MRP (0 when tax_inclusive)
    tax_included_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_included_paisa >= 0), -- informational: tax contained in MRP
    line_total_paisa INTEGER NOT NULL,
    CHECK (line_total_paisa = mrp_per_ea_paisa * sold_ea - discount_paisa + tax_paisa)
);
CREATE INDEX IF NOT EXISTS idx_sales_items_invoice ON sales_items(invoice_id);

CREATE TABLE IF NOT EXISTS patient_refill_schedules (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    patient_name TEXT NOT NULL DEFAULT 'Walk-in Patient',
    patient_phone TEXT NOT NULL,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    days_supply INTEGER NOT NULL CHECK (days_supply >= 15),
    next_refill_date TEXT NOT NULL, -- YYYY-MM-DD
    reminded_at TEXT
);

-- Narcotics / controlled register: sales, receipts, returns, write-offs and adjustments (running balance via view)
CREATE TABLE IF NOT EXISTS narcotics_register (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    entry_type TEXT NOT NULL CHECK (entry_type IN ('SALE', 'RECEIPT', 'CUSTOMER_RETURN', 'SUPPLIER_RETURN', 'WRITEOFF', 'ADJUSTMENT')),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    qty_in_ea INTEGER NOT NULL DEFAULT 0 CHECK (qty_in_ea >= 0),
    qty_out_ea INTEGER NOT NULL DEFAULT 0 CHECK (qty_out_ea >= 0),
    ref_number TEXT NOT NULL,
    patient_name TEXT NOT NULL DEFAULT '',
    patient_id_phone TEXT NOT NULL DEFAULT '',
    doctor_name TEXT NOT NULL DEFAULT '',
    prescription_ref TEXT NOT NULL DEFAULT '',
    created_by INTEGER NOT NULL REFERENCES users(id),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (qty_in_ea + qty_out_ea > 0),
    CHECK (entry_type <> 'SALE' OR (patient_name <> '' AND patient_id_phone <> '' AND doctor_name <> '' AND prescription_ref <> '')),
    UNIQUE (counter_id, chain_seq)
);

-- Customer returns (RET-INV). Stock restoration is a CUSTOMER_RETURN_IN movement.
CREATE TABLE IF NOT EXISTS customer_returns (
    id INTEGER PRIMARY KEY,
    return_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER NOT NULL REFERENCES shifts(id),
    original_invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    refund_mode TEXT NOT NULL CHECK (refund_mode IN ('CASH', 'BANK_ONLINE', 'CREDIT_ADJUST')),
    refund_amount_paisa INTEGER NOT NULL CHECK (refund_amount_paisa >= 0),
    processed_by INTEGER NOT NULL REFERENCES users(id),
    approved_by INTEGER NOT NULL REFERENCES users(id), -- Owner, or the cashier themself when can_process_customer_return is granted
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS customer_return_items (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL REFERENCES customer_returns(id),
    sales_item_id INTEGER NOT NULL REFERENCES sales_items(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    returned_ea INTEGER NOT NULL CHECK (returned_ea > 0),
    refund_line_total_paisa INTEGER NOT NULL CHECK (refund_line_total_paisa >= 0)
);

-- 15. Finance vouchers & party ledger (running balance is computed in v_party_statement)
CREATE TABLE IF NOT EXISTS ledger_vouchers (
    id INTEGER PRIMARY KEY,
    voucher_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER REFERENCES shifts(id),
    voucher_type TEXT NOT NULL CHECK (voucher_type IN ('CRV_CUSTOMER_RECEIPT', 'SPV_SUPPLIER_PAYMENT', 'EXPENSE')),
    party_id INTEGER, -- CRV -> customers.id, SPV -> suppliers.id, EXPENSE -> NULL
    expense_category TEXT NOT NULL DEFAULT '',
    payment_channel TEXT NOT NULL CHECK (payment_channel IN ('CASH', 'BANK_ONLINE', 'CHEQUE')),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    notes TEXT NOT NULL DEFAULT '',
    created_by INTEGER NOT NULL REFERENCES users(id),
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK ((voucher_type = 'EXPENSE' AND party_id IS NULL) OR (voucher_type <> 'EXPENSE' AND party_id IS NOT NULL)),
    UNIQUE (counter_id, chain_seq)
);

-- Sign convention: CUSTOMER balance = SUM(debit - credit) (receivable +); SUPPLIER balance = SUM(credit - debit) (payable +)
CREATE TABLE IF NOT EXISTS party_ledger_entries (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    party_type TEXT NOT NULL CHECK (party_type IN ('CUSTOMER', 'SUPPLIER')),
    party_id INTEGER NOT NULL,
    ref_type TEXT NOT NULL CHECK (ref_type IN ('INVOICE', 'CRV', 'RET_INV', 'GRN', 'SPV', 'RET_GP_CREDIT', 'OPENING_BALANCE')),
    ref_number TEXT NOT NULL,
    debit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (debit_paisa >= 0),
    credit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_paisa >= 0),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (debit_paisa + credit_paisa > 0 AND (debit_paisa = 0 OR credit_paisa = 0)),
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_party_ledger_party ON party_ledger_entries(party_type, party_id);


-- 15b. v5.2 additions: supplier payment allocation (aging), receipt reprint log, external chain anchors, LAN sync cursor
CREATE TABLE IF NOT EXISTS supplier_payment_allocations (
    id INTEGER PRIMARY KEY,
    voucher_id INTEGER NOT NULL REFERENCES ledger_vouchers(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    UNIQUE (voucher_id, grn_id)
);

CREATE TABLE IF NOT EXISTS receipt_reprints (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    printed_by INTEGER NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
);

-- Chain heads recorded for external comparison (printed on shift-close slips, embedded in backup names)
CREATE TABLE IF NOT EXISTS chain_anchors (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    table_name TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    row_hash TEXT NOT NULL,
    anchored_for TEXT NOT NULL, -- 'SHIFT_CLOSE' | 'BACKUP'
    created_at TEXT NOT NULL
);

-- Pull cursor per remote counter (last outbox id applied from that counter)
CREATE TABLE IF NOT EXISTS lan_sync_cursor (
    remote_counter_id INTEGER PRIMARY KEY REFERENCES counters(id),
    last_outbox_id INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- One OPEN shift per cashier per counter
CREATE UNIQUE INDEX IF NOT EXISTS uq_one_open_shift ON shifts(counter_id, cashier_id) WHERE status = 'OPEN';

-- 16. Backup logs, offline job queue, PIN/clock recovery challenges, black-box audit trail
CREATE TABLE IF NOT EXISTS backup_logs (
    id INTEGER PRIMARY KEY,
    layer TEXT NOT NULL CHECK (layer IN ('L2_LOCAL', 'L2_USB', 'L3_SYNC_FOLDER', 'L4_CLOUD_API', 'RESTORE')),
    destination_path TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL DEFAULT 0,
    sha256_hex TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL CHECK (status IN ('SUCCESS', 'FAILED')),
    error_msg TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS offline_job_queue (
    id INTEGER PRIMARY KEY,
    job_type TEXT NOT NULL CHECK (job_type IN ('CLOUD_BACKUP_UPLOAD', 'WHATSAPP_PO_PDF', 'FBR_INVOICE_SUBMIT')),
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING', 'COMPLETED', 'FAILED')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_error TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS recovery_challenges (
    id INTEGER PRIMARY KEY,
    purpose TEXT NOT NULL CHECK (purpose IN ('OWNER_PIN_RESET', 'CLOCK_UNLOCK')),
    nonce TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT NOT NULL,
    used_at TEXT
);

CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    user_id INTEGER REFERENCES users(id),
    reference_code TEXT NOT NULL DEFAULT '',
    details TEXT NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

-- 17. Immutability guards: posted/chained records can never be updated or deleted
-- (v5.2.7, migration src-tauri/core/migrations/0008_immutability_guards.sql, adds the guards for non-draft purchase_orders and
--  their po_items, COMPLETED_LOCKED cycle_counts and their cycle_count_items, and batch_recalls; this baseline is not changed.)
CREATE TRIGGER IF NOT EXISTS imm_audit_upd BEFORE UPDATE ON audit_log BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_audit_del BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_move_upd BEFORE UPDATE ON stock_movements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_move_del BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_vch_upd BEFORE UPDATE ON ledger_vouchers BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_vch_del BEFORE DELETE ON ledger_vouchers BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_ple_upd BEFORE UPDATE ON party_ledger_entries BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_ple_del BEFORE DELETE ON party_ledger_entries BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_narc_upd BEFORE UPDATE ON narcotics_register BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_narc_del BEFORE DELETE ON narcotics_register BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grn_upd BEFORE UPDATE ON grns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grn_del BEFORE DELETE ON grns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grni_upd BEFORE UPDATE ON grn_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grni_del BEFORE DELETE ON grn_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_cret_upd BEFORE UPDATE ON customer_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_cret_del BEFORE DELETE ON customer_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_creti_upd BEFORE UPDATE ON customer_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_creti_del BEFORE DELETE ON customer_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sret_upd BEFORE UPDATE ON supplier_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sret_del BEFORE DELETE ON supplier_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sreti_upd BEFORE UPDATE ON supplier_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sreti_del BEFORE DELETE ON supplier_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_scs_upd BEFORE UPDATE ON supplier_claim_settlements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_scs_del BEFORE DELETE ON supplier_claim_settlements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_wo_upd BEFORE UPDATE ON stock_writeoffs BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_wo_del BEFORE DELETE ON stock_writeoffs BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_pay_upd BEFORE UPDATE ON invoice_payments BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_pay_del BEFORE DELETE ON invoice_payments BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_inv_del BEFORE DELETE ON sales_invoices BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- sales_invoices: only fbr_status / fbr_invoice_no may change after posting (excluded from hash)
CREATE TRIGGER IF NOT EXISTS imm_inv_upd BEFORE UPDATE OF invoice_number, counter_id, shift_id, cashier_id, customer_id, payment_mode, subtotal_paisa, discount_total_paisa, tax_total_paisa, rounding_diff_paisa, grand_total_paisa, offline_qr_payload, items_digest, chain_seq, prev_hash, row_hash, created_at ON sales_invoices BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_si_del BEFORE DELETE ON sales_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- sales_items: only returned_ea may change after posting
CREATE TRIGGER IF NOT EXISTS imm_si_upd BEFORE UPDATE OF invoice_id, medicine_id, batch_id, is_foc, sold_ea, dose_pattern, duration_code, days_supply, cost_per_ea_paisa, mrp_per_ea_paisa, discount_rule_id, discount_bp, discount_paisa, tax_bp, tax_paisa, tax_included_paisa, line_total_paisa ON sales_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_shift_del BEFORE DELETE ON shifts BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_shift_upd BEFORE UPDATE ON shifts WHEN OLD.status = 'CLOSED_LOCKED' BEGIN SELECT RAISE(ABORT, 'TREZQORA: locked shift'); END;
CREATE TRIGGER IF NOT EXISTS imm_batch_del BEFORE DELETE ON stock_batches BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;

-- v5.2 guards
CREATE TRIGGER IF NOT EXISTS imm_rr_upd BEFORE UPDATE ON receipt_reprints BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_rr_del BEFORE DELETE ON receipt_reprints BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_anchor_upd BEFORE UPDATE ON chain_anchors BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_anchor_del BEFORE DELETE ON chain_anchors BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_spa_upd BEFORE UPDATE ON supplier_payment_allocations BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_spa_del BEFORE DELETE ON supplier_payment_allocations BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- stock_batches: only remaining_ea / batch_status may change after creation
CREATE TRIGGER IF NOT EXISTS imm_batch_upd BEFORE UPDATE OF medicine_id, grn_id, grn_item_id, po_item_id, batch_number, expiry_date, drap_serial, is_foc, cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, created_at ON stock_batches BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- no posting into a shift that is not OPEN
CREATE TRIGGER IF NOT EXISTS guard_inv_shift BEFORE INSERT ON sales_invoices WHEN (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;
CREATE TRIGGER IF NOT EXISTS guard_cret_shift BEFORE INSERT ON customer_returns WHEN (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;
CREATE TRIGGER IF NOT EXISTS guard_vch_shift BEFORE INSERT ON ledger_vouchers WHEN NEW.shift_id IS NOT NULL AND (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;

-- 18. Views
CREATE VIEW IF NOT EXISTS v_supplier_claims AS
SELECT sr.id AS return_id, sr.gate_pass_number, sr.supplier_id, sr.grn_id, sr.total_paid_cost_paisa,
       CASE WHEN s.id IS NULL THEN 'PENDING_CLAIM'
            WHEN s.settlement_type = 'CREDIT_NOTE' THEN 'SETTLED_CREDIT'
            ELSE 'SETTLED_REPLACEMENT' END AS claim_status,
       COALESCE(s.credit_amount_paisa, 0) AS settled_credit_paisa
FROM supplier_returns sr LEFT JOIN supplier_claim_settlements s ON s.return_id = sr.id;

CREATE VIEW IF NOT EXISTS v_party_statement AS
SELECT id, party_type, party_id, ref_type, ref_number, debit_paisa, credit_paisa, created_at,
       SUM(CASE party_type WHEN 'CUSTOMER' THEN debit_paisa - credit_paisa ELSE credit_paisa - debit_paisa END)
           OVER (PARTITION BY party_type, party_id ORDER BY created_at, counter_id, id) AS running_balance_paisa
FROM party_ledger_entries;

CREATE VIEW IF NOT EXISTS v_narcotics_balance AS
SELECT id, medicine_id, batch_id, entry_type, ref_number, qty_in_ea, qty_out_ea, created_at,
       SUM(qty_in_ea - qty_out_ea) OVER (PARTITION BY medicine_id ORDER BY created_at, counter_id, id) AS running_balance_ea
FROM narcotics_register;

CREATE VIEW IF NOT EXISTS v_stock_discrepancies AS
SELECT b.id AS batch_id, b.medicine_id, b.remaining_ea AS cached_ea,
       COALESCE((SELECT SUM(m.qty_ea) FROM stock_movements m WHERE m.batch_id = b.id), 0) AS movement_sum_ea
FROM stock_batches b
WHERE b.remaining_ea < 0
   OR b.remaining_ea <> COALESCE((SELECT SUM(m.qty_ea) FROM stock_movements m WHERE m.batch_id = b.id), 0);
