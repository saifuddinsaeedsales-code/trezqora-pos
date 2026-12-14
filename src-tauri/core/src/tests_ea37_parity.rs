//! EA-37 (enterprise audit): the DEMO mock (`src/lib/mock.ts`) re-implements some rules for the browser preview.
//! `testdata/mock_parity.json` holds shared cases: this file checks the real Rust rules on them, and
//! `src/lib/mock.parity.build.test.ts` checks the mock on the same file, so a rule changed on one side only fails a test.
//! All data is synthetic.
use crate::grn::{self, MrpLine};
use crate::money;
use crate::pos::SaleInput;
use crate::tests_stage2::fx;
use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
use serde_json::Value;

fn cases() -> Value {
    serde_json::from_str(include_str!("../testdata/mock_parity.json")).expect("parity file is JSON")
}

fn rows(v: &Value) -> &Vec<Value> {
    v.as_array().expect("array")
}

#[test]
fn rupee_rounding_matches_the_shared_cases() {
    let c = cases();
    for r in rows(&c["rupeeRounding"]) {
        let (p, d) = (r[0].as_i64().unwrap(), r[1].as_i64().unwrap());
        assert_eq!(money::rupee_rounding_diff(p), d, "{p}");
    }
}

#[test]
fn format_paisa_matches_the_shared_cases() {
    let c = cases();
    for r in rows(&c["formatPaisa"]) {
        assert_eq!(money::format_paisa(r[0].as_i64().unwrap()), r[1].as_str().unwrap());
    }
}

#[test]
fn the_mrp_warning_matches_the_shared_cases() {
    let c = cases();
    let brand = c["mrpWarning"]["brand"].as_str().unwrap();
    for r in rows(&c["mrpWarning"]["cases"]) {
        let (last, mrp) = (r[0].as_i64().unwrap(), r[1].as_i64().unwrap());
        let f = fx();
        let med = medicine(&f, brand, "TABLET", 0, false);
        stock(&f, med, &[("PAR-1", "12/28", 10, 0, 1, last)]);
        let got = grn::mrp_check(
            &f.ctx,
            &f.owner,
            &[MrpLine {
                medicine_id: med,
                mrp_per_ea_paisa: mrp,
            }],
        )
        .unwrap();
        assert_eq!(got.first().map(String::as_str), r[2].as_str(), "{last} -> {mrp}");
        assert!(got.len() <= 1);
    }
}

#[test]
fn the_bill_request_id_check_matches_the_shared_cases() {
    let c = cases();
    for r in rows(&c["requestId"]) {
        let id = r[0].as_str().unwrap();
        let f = fx();
        let med = medicine(&f, "Parityid", "TABLET", 0, false);
        stock(&f, med, &[("PID-1", "12/28", 10, 0, 1_000, 2_000)]);
        open(&f, &f.owner);
        let mut v = serde_json::to_value(sale(vec![line(med, 1)])).unwrap();
        v["requestId"] = Value::String(id.into());
        let input: SaleInput = serde_json::from_value(v).unwrap();
        match (sell(&f, &f.owner, input), r[1].as_str()) {
            (Ok(_), None) => {}
            (Err(e), Some(want)) => assert_eq!(e.to_string(), want, "{id:?}"),
            (got, want) => panic!("{id:?}: got {:?}, want {want:?}", got.map(|s| s.invoice_number)),
        }
    }
}
