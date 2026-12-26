//! A page caught up with its own line has no changes and needs no reset.
use super::ChangeStore;
use crate::backend::support;
use dispatch_core::testing;

#[test]
fn each_line_distinguishes_a_current_page_from_one_behind_or_out_of_range() {
    support::install();
    let (_root, store, dsp) = testing::bootstrapped();
    let since = |line, after| {
        store
            .communications_changed_since(&dsp, line, after)
            .unwrap()
    };
    let desk = Some("front_desk");
    for line in [None, desk] {
        assert_eq!(since(line, 0), (Some(vec![]), 0));
    }

    // Revisions count across both lines, leaving gaps on each.
    let db = store.dsp(&dsp).unwrap();
    db.exec(
        "INSERT INTO communications_changes (revision, line, conversation_id) VALUES \
         (11, NULL, 'own_a'), (15, 'front_desk', 'desk_a'), \
         (20, NULL, 'own_b'), (23, 'front_desk', 'desk_b')",
        [],
    )
    .unwrap();
    for (line, first, latest, id) in [(None, 11, 20, "own_b"), (desk, 15, 23, "desk_b")] {
        assert_eq!(since(line, latest), (Some(vec![]), latest));
        assert_eq!(since(line, first), (Some(vec![id.to_owned()]), latest));
        assert_eq!(since(line, first - 2), (None, latest));
        assert_eq!(since(line, latest + 1), (None, latest));
    }
}
