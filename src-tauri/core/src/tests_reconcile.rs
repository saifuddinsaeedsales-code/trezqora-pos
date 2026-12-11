//! Control-total reconciliations A1-A7 (PRINCIPLES_GAP_REPORT section c, P11). Each test posts real documents through
//! the normal Rust paths and then checks one control total straight from the database rows.
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, stock};
use crate::verifier;

fn return_one(f: &Fx, invoice_number: &str, sales_item_id: i64, ea: i64, mode: &str) -> custret::CustomerReturnResult {
    custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: invoice_number.into(),
            lines: vec![ReturnLine {
                sales_item_id,
                returned_ea: ea,
            }],
            refund_mode: mode.into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap()
}

// ------------------------------------------------------------------ A1: returned_ea cache = Σ return items

#[test]
fn a1_verifier_reports_a_returned_ea_cache_that_disagrees_with_the_return_items() {
    let f = fx();
    let m = medicine(&f, "Recofen", "TABLET", 0, false);
    stock(&f, m, &[("RC-1", "12/28", 20, 0, 500, 1_000)]);
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    let item = q(&f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", inv.invoice_id));
    return_one(&f, &inv.invoice_number, item, 1, "CASH");
    return_one(&f, &inv.invoice_number, item, 1, "CASH");
    let clean = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(clean.ok, "{:?}", clean.issues);

    // `returned_ea` is a cache outside the hash; tampering it would let more be "returned" than was sold.
    f.ctx
        .conn
        .execute("UPDATE sales_items SET returned_ea = 4 WHERE id = ?1", [item])
        .unwrap();
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(!r.ok);
    let hits: Vec<_> = r.issues.iter().filter(|i| i.kind == "RETURNS").collect();
    assert_eq!(hits.len(), 1, "{:?}", r.issues);
    assert!(
        hits[0].detail.contains(&inv.invoice_number) && hits[0].detail.contains("cached 4") && hits[0].detail.contains("returns 2"),
        "{}",
        hits[0].detail
    );

    // Lowered below the real returns is caught too (it would hide a return from the next return's limit).
    f.ctx
        .conn
        .execute("UPDATE sales_items SET returned_ea = 0 WHERE id = ?1", [item])
        .unwrap();
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert_eq!(r.issues.iter().filter(|i| i.kind == "RETURNS").count(), 1, "{:?}", r.issues);
}
