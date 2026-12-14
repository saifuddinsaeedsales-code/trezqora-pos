-- v5.2.9 (EA-07, enterprise audit): additive. One new local table; no existing table, column, trigger, chained field or
-- stored value changes. The POS screen sends one request id per bill with "post"; the id is stored here in the same
-- transaction as the invoice, so a second post of the same bill (double key press, retry after a lost reply) is refused
-- with the invoice already posted instead of selling twice. Local to this install: not chained, not synced. Rows are
-- immutable.
-- Rollback (no data loss; posting then has only the screen's own double-post guard, as before):
--   DROP TABLE IF EXISTS sale_post_requests;
--   DELETE FROM schema_migrations WHERE version = '5.2.9';
CREATE TABLE IF NOT EXISTS sale_post_requests (
    request_id TEXT PRIMARY KEY CHECK (length(request_id) BETWEEN 8 AND 64),
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    created_at TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS imm_sale_post_requests_upd BEFORE UPDATE ON sale_post_requests BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sale_post_requests_del BEFORE DELETE ON sale_post_requests BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
