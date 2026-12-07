-- v5.2.1 (Stage 1): encrypted secrets store (chain_master_secret). Values are AES-256-GCM sealed with a key
-- derived from the DB master key, so a rehost (hardware re-wrap) never touches them.
CREATE TABLE IF NOT EXISTS secrets (
    name TEXT PRIMARY KEY,
    value_enc BLOB NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS imm_secrets_upd BEFORE UPDATE ON secrets BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_secrets_del BEFORE DELETE ON secrets BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
INSERT OR IGNORE INTO schema_migrations(version, description) VALUES ('5.2.1', 'Stage 1: secrets table');
