//! What a day's reading keeps from pass to pass, and when it is done.
use super::*;

fn scope(date: String) -> Scope {
    Scope {
        date,
        station: "TST1".into(),
        service_area_id: "area-1".into(),
        provider: "provider-1".into(),
        timezone: "America/Los_Angeles".into(),
    }
}
fn over() -> Scope {
    scope("2026-09-15".into())
}
fn listed(id: &str, revision: &str) -> Candidate {
    Candidate {
        id: id.into(),
        transporter_id: "driver-1".into(),
        driver: "Fixture Driver".into(),
        route: "CX1".into(),
        route_complete: true,
        meals: Vec::new(),
        unreadable: None,
        revision: revision.into(),
    }
}
/// Takes the list, then keeps each of its routes as read.
fn read(records: &mut Records<'_>, candidates: &[Candidate]) {
    records.list(candidates).unwrap();
    for c in candidates {
        records.add(c, Some(without_meals(c, now())));
    }
}

#[test]
fn a_later_list_may_name_more_routes_but_never_fewer() {
    let scope = over();
    let mut records = Records::new(&scope, &[]);
    let (one, two, three) = (listed("1", "a"), listed("2", "a"), listed("3", "a"));
    records.list(&[one.clone(), two.clone()]).unwrap();
    records.list(&[one.clone(), two.clone(), three]).unwrap();
    // The route the second list added may not leave either.
    let error = records.list(&[one, two]).unwrap_err();
    assert_eq!(error.code, "cortex_membership_regressed");
}

#[test]
fn a_day_is_whole_once_every_listed_route_is_read_at_its_latest_revision() {
    let scope = over();
    let mut records = Records::new(&scope, &[]);
    let (one, two) = (listed("1", "a"), listed("2", "a"));
    read(&mut records, std::slice::from_ref(&one));
    assert!(records.whole(std::slice::from_ref(&one)));
    let list = [one.clone(), two.clone()];
    assert!(!records.whole(&list), "a route the list added is not read");
    read(&mut records, &list);
    assert!(records.whole(&list));

    let changed = [one, listed("2", "b")];
    assert!(!records.whole(&changed), "a meal changed since its read");
    // The route changed again while it was read: its old record is no longer the day's.
    records.add(&changed[1], None);
    assert!(!records.whole(&list));
    records.add(&changed[1], Some(without_meals(&changed[1], now())));
    assert!(records.whole(&changed));

    let day = records.capture().unwrap();
    let ids: Vec<_> = day.itineraries.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
}

#[test]
fn a_day_settles_only_once_it_is_over_with_every_route_complete_and_read() {
    let past = over();
    let list = [listed("1", "a"), listed("2", "a")];
    let mut records = Records::new(&past, &[]);
    assert!(!records.settled(&list), "nothing is read");
    read(&mut records, &list);
    assert!(records.settled(&list));
    let mut running = list.clone();
    running[1].route_complete = false;
    assert!(!records.settled(&running), "a route still runs");

    let zone = dispatch_core::foundation::clock::zone(&past.timezone).unwrap();
    let today = scope(dispatch_core::foundation::clock::today(&zone).to_string());
    let mut records = Records::new(&today, &[]);
    read(&mut records, &list);
    assert!(records.whole(&list));
    assert!(!records.settled(&list), "the day is not over");
}
