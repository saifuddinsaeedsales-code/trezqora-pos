//! EA-35 (enterprise audit): an MRP typed on a GRN that differs a lot from the medicine's last batch MRP gets a
//! warning before posting (a typing slip such as Rs 1,200 instead of Rs 120 would otherwise go straight to the
//! shelf price). The warning never blocks the GRN. All data is synthetic.
use crate::grn::{self, MrpLine};
use crate::tests_stage2::fx;
use crate::tests_stage4::{medicine, stock};

#[test]
fn a_big_mrp_change_from_the_last_batch_is_warned_and_a_small_one_is_not() {
    let f = fx();
    let med = medicine(&f, "Mrpcheck", "TABLET", 0, false);
    stock(&f, med, &[("MR-1", "12/28", 100, 0, 1_000, 2_000)]); // last MRP Rs 20.00 per EA
    let fresh = medicine(&f, "Newbrand", "TABLET", 0, false);
    let line = |m: i64, mrp: i64| MrpLine {
        medicine_id: m,
        mrp_per_ea_paisa: mrp,
    };
    let w = grn::mrp_check(&f.ctx, &f.owner, &[line(med, 20_000)]).unwrap();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("Mrpcheck") && w[0].contains("900% above") && w[0].contains("20.00"),
        "{}",
        w[0]
    );
    let w = grn::mrp_check(&f.ctx, &f.owner, &[line(med, 1_000)]).unwrap();
    assert!(w.len() == 1 && w[0].contains("50% below"), "{w:?}");
    // Within 20 %: no warning. A medicine never received before: nothing to compare.
    assert!(grn::mrp_check(&f.ctx, &f.owner, &[line(med, 2_300), line(fresh, 99_999)])
        .unwrap()
        .is_empty());
}

#[test]
fn the_mrp_check_needs_the_grn_right() {
    let f = fx();
    let med = medicine(&f, "Mrpright", "TABLET", 0, false);
    let l = [MrpLine {
        medicine_id: med,
        mrp_per_ea_paisa: 100,
    }];
    assert!(
        grn::mrp_check(&f.ctx, &f.cashier, &l).is_err(),
        "a cashier without tm_grn is refused"
    );
}
