//! Automations's storage, against a real store in a temporary directory.
use super::*;
use dispatch_core::testing;

#[test]
fn keeps_what_it_adds_for_each_dsp() {
    testing::install(&[], &[&crate::FEATURE]);
    let (_root, store, dsp) = testing::bootstrapped();
    let owner = testing::a_user(&store);
    let other = store.new_dsp("Other DSP", "UTC", &owner, false).unwrap().id;
    assert!(store.automations_items(&dsp).unwrap().is_empty());
    let added = store.add_automations_item(&dsp, "First").unwrap();
    store.add_automations_item(&other, "Second").unwrap();
    assert_eq!(added.name, "First");
    assert_eq!(store.automations_items(&dsp).unwrap(), vec![added]);
    let theirs = store.automations_items(&other).unwrap();
    assert_eq!(
        theirs
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["Second"]
    );
}
