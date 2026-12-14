//! EA-20 (enterprise audit): every migration has a scripted rollback, tested here on a database with data. The
//! additive migrations 5.2.4 to 5.2.10 roll back one at a time, newest first, after a verified safety copy; the
//! schema then equals a database built only up to the previous version, every posted row is kept, and the forward
//! migration applies again. Rollbacks that would destroy data (5.2.0 to 5.2.3: the chain secret, LAN sync, quarantine
//! and chain heads; 5.2.4 while an open bill draft exists) are refused. All data is synthetic.
use crate::migrations;
use crate::tests_stage2::fx;
use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
use rusqlite::Connection;
use std::collections::BTreeSet;

/// (type, name) of every schema object plus every table's columns: enough to tell two schemas apart.
fn shape(c: &Connection) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let objs: Vec<(String, String)> = {
        let mut st = c
            .prepare("SELECT type, name FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    for (ty, name) in objs {
        if ty == "table" {
            let mut st = c.prepare(&format!("PRAGMA table_xinfo(\"{name}\")")).unwrap();
            let cols: Vec<String> = st.query_map([], |r| r.get::<_, String>(1)).unwrap().map(|x| x.unwrap()).collect();
            out.insert(format!("table {name} ({})", cols.join(",")));
        } else {
            out.insert(format!("{ty} {name}"));
        }
    }
    out
}

/// A fresh database migrated only up to `upto` (inclusive).
fn reference(upto: &str) -> BTreeSet<String> {
    let c = crate::db::open_in_memory(&[5u8; 32]).unwrap();
    for m in migrations::all() {
        c.execute_batch(&m.sql).unwrap();
        c.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            rusqlite::params![m.version, m.description],
        )
        .unwrap();
        if m.version == upto {
            break;
        }
    }
    shape(&c)
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn each_additive_migration_rolls_back_and_reapplies_on_a_database_with_data() {
    let f = fx();
    let med = medicine(&f, "Rollbackol", "TABLET", 0, false);
    stock(&f, med, &[("RB-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(med, 3)])).unwrap();
    let path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    let mut c = crate::db::open(&path, &key).unwrap();
    let full = shape(&c);
    let data = |c: &Connection| {
        [
            count(c, "SELECT count(*) FROM sales_invoices"),
            count(c, "SELECT count(*) FROM audit_log"),
            count(c, "SELECT count(*) FROM stock_movements"),
            count(c, "SELECT count(*) FROM grns"),
        ]
    };
    let before = data(&c);
    let steps = [
        ("5.2.10", "5.2.9"),
        ("5.2.9", "5.2.8"),
        ("5.2.8", "5.2.7"),
        ("5.2.7", "5.2.6"),
        ("5.2.6", "5.2.5"),
        ("5.2.5", "5.2.4"),
        ("5.2.4", "5.2.3"),
    ];
    for (v, prev) in steps {
        // Only the newest applied migration can be rolled back.
        if v != "5.2.4" {
            assert!(migrations::rollback_last(&mut c, "5.2.4", &|| Ok(())).is_err(), "out of order");
        }
        let copies = std::cell::Cell::new(0);
        migrations::rollback_last(&mut c, v, &|| {
            copies.set(copies.get() + 1);
            crate::app::conn_checkpoint_copy(&path, &key, "2026-12-12 10:00:00")
        })
        .unwrap_or_else(|e| panic!("rollback {v}: {e}"));
        assert_eq!(copies.get(), 1, "{v}: a verified safety copy is taken first");
        assert_eq!(shape(&c), reference(prev), "{v}: schema equals a database built up to {prev}");
        assert_eq!(data(&c), before, "{v}: posted data is kept");
    }
    // 5.2.3 and older would destroy data: refused, nothing changed.
    let at_523 = shape(&c);
    let e = migrations::rollback_last(&mut c, "5.2.3", &|| Ok(())).unwrap_err();
    assert!(e.to_string().contains("cannot be rolled back"), "{e}");
    assert_eq!(shape(&c), at_523);
    // Forward again: every rolled-back migration re-applies and the schema is complete.
    let again = migrations::run(&mut c, &|| Ok(())).unwrap();
    assert_eq!(again, vec!["5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]);
    assert_eq!(shape(&c), full);
    assert_eq!(data(&c), before);
}

#[test]
fn rollback_of_the_draft_table_is_refused_while_a_bill_draft_exists() {
    let f = fx();
    let path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    let mut c = crate::db::open(&path, &key).unwrap();
    for v in ["5.2.10", "5.2.9", "5.2.8", "5.2.7", "5.2.6", "5.2.5"] {
        migrations::rollback_last(&mut c, v, &|| Ok(())).unwrap();
    }
    c.execute(
        "INSERT INTO pos_drafts(counter_id, user_id, draft_json, updated_at) VALUES (1, 1, '{}', '2026-12-12 10:00:00')",
        [],
    )
    .unwrap();
    let e = migrations::rollback_last(&mut c, "5.2.4", &|| Ok(())).unwrap_err();
    assert!(e.to_string().contains("open bill draft"), "{e}");
    assert_eq!(count(&c, "SELECT count(*) FROM pos_drafts"), 1);
}
