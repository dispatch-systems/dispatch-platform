use super::*;
use crate::api::types::LiveStop;

#[test]
fn only_time_changes_are_compact_and_reordering_forces_a_snapshot() {
    let before = LiveRouteDetail {
        cursor: "first".into(),
        id: "route".into(),
        updated_at: Some(1),
        stops: (0..3)
            .map(|number| LiveStop {
                id: format!("stop-{number}"),
                number,
                address: None,
                position: None,
                planned_at: None,
                expected_at: Some(1),
                packages: vec![],
            })
            .collect(),
    };
    let mut next = before.clone();
    next.stops[0].expected_at = None;
    next.stops[1].address = Some("Changed".into());
    let update = changes(&before, &next).unwrap();
    assert_eq!(update.estimates, [(0, None)]);
    assert_eq!(update.changes.len(), 1);
    assert_eq!(update.changes[0].0, 1);
    assert_eq!(update.changes[0].1.address.as_deref(), Some("Changed"));
    next.stops.swap(1, 2);
    assert!(changes(&before, &next).is_none());
}
