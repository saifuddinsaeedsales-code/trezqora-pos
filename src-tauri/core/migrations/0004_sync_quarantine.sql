-- v5.2.3 (Audit Fix Round): LAN sync quarantine + per-chain head anchors.
-- `lan_sync_quarantine`: rows received from another counter that could not be applied (constraint conflict such as a
-- duplicate customer phone or a double return, an invalid row, or a row that depends on a held row). They are kept
-- exactly as received; nothing is discarded or merged automatically. Local to this install: never synced. Rows are
-- immutable here; resolution actions will come with a later, separately approved migration.
-- `chain_heads`: the latest (chain_seq, row_hash) of every (counter, chained table), kept outside the chains and moved
-- by triggers in the same transaction as each chained insert (shifts: when the close sets chain_seq). The verifier
-- compares each chain's tail with its head and with the latest chain_anchors row to detect tail truncation.
CREATE TABLE IF NOT EXISTS lan_sync_quarantine (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    outbox_id INTEGER NOT NULL,                 -- the sender's outbox id
    origin_counter_id INTEGER NOT NULL,
    entity_table TEXT NOT NULL,
    entity_id INTEGER NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('INSERT', 'UPDATE')),
    entity_version INTEGER NOT NULL,
    payload_json TEXT NOT NULL,                 -- exactly as received
    reason TEXT NOT NULL,
    depends_on_table TEXT,                      -- set when held because a row it refers to is held
    depends_on_id INTEGER,
    status TEXT NOT NULL DEFAULT 'HELD' CHECK (status IN ('HELD')),
    held_at TEXT NOT NULL,
    UNIQUE (origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json)
);
CREATE INDEX IF NOT EXISTS idx_quarantine_entity ON lan_sync_quarantine(entity_table, entity_id);
CREATE TRIGGER IF NOT EXISTS imm_quarantine_upd BEFORE UPDATE ON lan_sync_quarantine BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_quarantine_del BEFORE DELETE ON lan_sync_quarantine BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;

CREATE TABLE IF NOT EXISTS chain_heads (
    counter_id INTEGER NOT NULL,
    table_name TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    row_hash TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (counter_id, table_name)
);
CREATE TRIGGER IF NOT EXISTS imm_heads_del BEFORE DELETE ON chain_heads BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_heads_back BEFORE UPDATE ON chain_heads WHEN NEW.chain_seq < OLD.chain_seq OR NEW.counter_id <> OLD.counter_id OR NEW.table_name <> OLD.table_name BEGIN SELECT RAISE(ABORT, 'TREZQORA: chain head cannot move back'); END;

INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'sales_invoices', chain_seq, row_hash FROM sales_invoices x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM sales_invoices y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'grns', chain_seq, row_hash FROM grns x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM grns y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'customer_returns', chain_seq, row_hash FROM customer_returns x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM customer_returns y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'supplier_returns', chain_seq, row_hash FROM supplier_returns x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM supplier_returns y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'supplier_claim_settlements', chain_seq, row_hash FROM supplier_claim_settlements x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM supplier_claim_settlements y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'ledger_vouchers', chain_seq, row_hash FROM ledger_vouchers x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM ledger_vouchers y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'shifts', chain_seq, row_hash FROM shifts x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM shifts y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'stock_writeoffs', chain_seq, row_hash FROM stock_writeoffs x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM stock_writeoffs y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'stock_movements', chain_seq, row_hash FROM stock_movements x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM stock_movements y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'party_ledger_entries', chain_seq, row_hash FROM party_ledger_entries x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM party_ledger_entries y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'narcotics_register', chain_seq, row_hash FROM narcotics_register x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM narcotics_register y WHERE y.counter_id = x.counter_id);
INSERT OR IGNORE INTO chain_heads(counter_id, table_name, chain_seq, row_hash) SELECT counter_id, 'audit_log', chain_seq, row_hash FROM audit_log x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM audit_log y WHERE y.counter_id = x.counter_id);

CREATE TRIGGER IF NOT EXISTS head_ins_sales_invoices AFTER INSERT ON sales_invoices WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'sales_invoices', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_grns AFTER INSERT ON grns WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'grns', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_customer_returns AFTER INSERT ON customer_returns WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'customer_returns', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_supplier_returns AFTER INSERT ON supplier_returns WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'supplier_returns', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_supplier_claim_settlements AFTER INSERT ON supplier_claim_settlements WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'supplier_claim_settlements', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_ledger_vouchers AFTER INSERT ON ledger_vouchers WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'ledger_vouchers', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_upd_shifts AFTER UPDATE OF chain_seq ON shifts WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'shifts', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_stock_writeoffs AFTER INSERT ON stock_writeoffs WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'stock_writeoffs', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_stock_movements AFTER INSERT ON stock_movements WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'stock_movements', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_party_ledger_entries AFTER INSERT ON party_ledger_entries WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'party_ledger_entries', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_narcotics_register AFTER INSERT ON narcotics_register WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'narcotics_register', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
CREATE TRIGGER IF NOT EXISTS head_ins_audit_log AFTER INSERT ON audit_log WHEN NEW.chain_seq IS NOT NULL BEGIN
    INSERT INTO chain_heads(counter_id, table_name, chain_seq, row_hash, updated_at) VALUES (NEW.counter_id, 'audit_log', NEW.chain_seq, NEW.row_hash, datetime('now'))
    ON CONFLICT(counter_id, table_name) DO UPDATE SET chain_seq = excluded.chain_seq, row_hash = excluded.row_hash, updated_at = excluded.updated_at
    WHERE excluded.chain_seq > chain_heads.chain_seq;
END;
