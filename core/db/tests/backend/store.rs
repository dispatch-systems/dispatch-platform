use super::*;
use crate::testing;

#[test]
fn databases_leased_at_once_are_closed_down_to_the_limit_as_their_leases_end() {
    testing::install(&[], &[]);
    let (_root, db, _) = testing::bootstrapped();
    let dsps: Vec<String> = (0..OPEN_DATABASES + 4)
        .map(|n| {
            db.new_dsp(&format!("DSP {n}"), "UTC", "test", false)
                .unwrap()
                .id
        })
        .collect();
    let leases: Vec<_> = dsps.iter().map(|dsp| db.dsp(dsp).unwrap()).collect();
    assert!(db.dsp_cache.0.borrow().len() >= leases.len());
    drop(leases);
    assert_eq!(db.dsp_cache.0.borrow().len(), OPEN_DATABASES);
    // Opening one more closes another at once, not only as its lease ends.
    let _one = db.dsp(&dsps[0]).unwrap();
    assert_eq!(db.dsp_cache.0.borrow().len(), OPEN_DATABASES);
}
