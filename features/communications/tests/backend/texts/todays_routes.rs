//! Today's Routes: while live route data holds today, its drivers by name, each with their route,
//! the work phone they have now and their work conversation, and the work phones nobody had that
//! texted today; nothing once it holds no day.
use super::*;
use crate::backend::support::{
    self, at, driver, phoned, phones, route, routed, saved, started, texted, today, van,
};
use crate::{ConversationState, Pace};
use dispatch_routes_contract::RouteDay;
use std::sync::Arc;

/// Today's Routes, as the page reads it.
async fn listed(state: &Arc<State>, dsp: &str) -> TodaysRoutes {
    let (shared, dsp) = (state.clone(), dsp.to_owned());
    state.read(move |db| read(db, &shared, &dsp)).await.unwrap()
}

#[tokio::test]
async fn todays_routes_lists_the_live_days_drivers_with_their_route_phone_and_texts_until_it_holds_no_day()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let now = |h, m| at(&zone, day, h, m);
    let today = day.to_string();
    support::know(
        &state,
        &dsp,
        vec![
            driver("avery", "Avery Diaz", "A1"),
            driver("blake", "Blake Moss", "B1"),
            driver("casey", "Casey Ruiz", "C1"),
        ],
        Vec::new(),
        vec![van("1FTVAN214", "214")],
    );
    // Avery drives CX14 behind, beside a rescue with fewer stops; Blake drove every stop of
    // CX09. Casey has a work phone today but is gone from the day's list.
    routed(
        &dsp,
        vec![
            RouteDay {
                progress: Some("BEHIND".into()),
                ..route(&today, "A1", "CX14", "1FTVAN214", 168, now(9, 20))
            },
            route(&today, "A1", "CX40", "1FTVAN040", 12, now(11, 0)),
            RouteDay {
                stops_completed: 159,
                ..route(&today, "B1", "CX09", "1FTVAN207", 159, now(9, 40))
            },
        ],
    );
    let earlier = vec![saved(yesterday, &[("D1", "2065550103")])];
    let live = phones(&[("A1", "2065550101"), ("C1", "2065550104")]);
    phoned(&state, &dsp, Some(&today), live, earlier.clone()).await;
    // Avery and Casey text; so does 0103, a work phone yesterday that nobody has today.
    texted(
        &state,
        &dsp,
        "+12065550101",
        "Tire light came on",
        now(9, 12),
    )
    .await;
    texted(
        &state,
        &dsp,
        "+12065550104",
        "Done, heading back",
        now(9, 30),
    )
    .await;
    texted(
        &state,
        &dsp,
        "+12065550103",
        "Who has the charger?",
        now(10, 0),
    )
    .await;

    let shown = listed(&state, &dsp).await;
    assert_eq!(shown.day.as_deref(), Some(today.as_str()));
    // As new as the last text, as the page's list counts it.
    let of = dsp.clone();
    let latest = state.read(move |db| db.communications_revision(&of, None));
    assert_eq!(shown.revision, latest.await.unwrap());
    let drivers: Vec<_> = shown
        .drivers
        .iter()
        .map(|each| {
            (
                each.person.name.as_str(),
                each.today.route.as_deref(),
                each.today.van.as_deref(),
                (each.today.stops, each.today.stops_done, each.today.pace),
                each.today.phone.as_deref(),
                each.conversation
                    .as_ref()
                    .map(|conversation| conversation.state),
            )
        })
        .collect();
    use ConversationState::Waiting;
    assert_eq!(
        drivers,
        [
            (
                "Avery Diaz",
                Some("CX14"),
                Some("214"),
                (Some(168), Some(84), Some(Pace::Behind)),
                Some("+12065550101"),
                Some(Waiting),
            ),
            (
                "Blake Moss",
                Some("CX09"),
                None,
                (Some(159), Some(159), Some(Pace::Done)),
                None,
                None,
            ),
            (
                "Casey Ruiz",
                None,
                None,
                (None, None, None),
                Some("+12065550104"),
                Some(Waiting),
            ),
        ]
    );
    let phones: Vec<_> = shown
        .phones
        .iter()
        .map(|each| (each.with.name.as_str(), each.state))
        .collect();
    assert_eq!(phones, [("(206) 555-0103", Waiting)]);

    // The last routes disappear while the day is still live. Today's texts still belong here.
    routed(&dsp, Vec::new());
    let gone = listed(&state, &dsp).await;
    assert_eq!(gone.day, shown.day);
    let ids: Vec<_> = gone
        .drivers
        .iter()
        .map(|each| each.driver_id.as_str())
        .collect();
    assert_eq!(ids, ["A1", "C1"]);
    assert!(
        gone.drivers
            .iter()
            .all(|each| !each.routed && each.conversation.is_some())
    );
    assert_eq!(gone.phones.len(), 1);
    assert_eq!(gone.phones[0].id, shown.phones[0].id);

    // Once live route data holds no day, as after the stop, it lists nothing.
    phoned(&state, &dsp, None, Vec::new(), earlier).await;
    let shown = listed(&state, &dsp).await;
    assert_eq!(
        (shown.day, shown.drivers.len(), shown.phones.len()),
        (None, 0, 0)
    );
}

#[tokio::test]
async fn todays_routes_names_every_van_and_skips_contacts_until_an_unassigned_phone_texts() {
    support::install();
    let (_root, store, dsp) = dispatch_core::testing::bootstrapped();
    support::pair_own(&store, &dsp, "+12065550100");
    let state = State::new(store.config.clone()).unwrap();
    let (zone, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // A hundred and one drivers, each in a van of their own, named as the driver is.
    let ids: Vec<String> = (0..101).map(|n| format!("D{n:03}")).collect();
    let vin = |id: &str| format!("1FTVAN{id}");
    let name = |id: &str| format!("Driver {id}");
    support::know(
        &state,
        &dsp,
        ids.iter().map(|id| driver(id, &name(id), id)).collect(),
        Vec::new(),
        ids.iter().map(|id| van(&vin(id), &name(id))).collect(),
    );
    let wave = at(&zone, day, 9, 0);
    routed(
        &dsp,
        ids.iter()
            .map(|id| route(&today, id, "CX01", &vin(id), 10, wave))
            .collect(),
    );
    let live = phones(&[("D100", "2065550101")]);
    let earlier = vec![saved(day.yesterday().unwrap(), &[("D000", "5550000001")])];
    phoned(&state, &dsp, Some(&today), live, earlier).await;

    // With no work conversations, the read stays bounded even with a large address book.
    let db = store.dsp(&dsp).unwrap();
    db.exec(
        "WITH RECURSIVE contacts(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM contacts WHERE n<5000) \
         INSERT INTO communications_contacts(number,name,saved_by,saved_at) \
         SELECT printf('+1555000%04d',n),'Contact '||n,'me',1000 FROM contacts",
        [],
    )
    .unwrap();
    let bounded = || {
        let _budget = support::ReadBudget::new(&db.0);
        read(&store, &state, &dsp).unwrap()
    };
    let shown = bounded();
    assert_eq!(shown.day.as_deref(), Some(today.as_str()));
    assert!(shown.phones.is_empty());
    assert_eq!(shown.drivers.len(), 101);
    assert_eq!(
        shown.drivers[100].today.phone.as_deref(),
        Some("+12065550101")
    );
    assert!(
        shown
            .drivers
            .iter()
            .all(|each| each.today.van.as_deref() == Some(each.person.name.as_str()))
    );

    // A driver's first text still needs no address book.
    let id = texted(&state, &dsp, "+12065550101", "Ready", wave).await;
    let assigned = bounded();
    let conversation = assigned.drivers[100].conversation.as_ref().unwrap();
    assert_eq!(conversation.last.as_ref().unwrap().id, id);

    // Yesterday's work phone has nobody today, so show its saved name.
    texted(&state, &dsp, "+15550000001", "Spare", wave).await;
    let mixed = read(&store, &state, &dsp).unwrap();
    assert_eq!(mixed.phones[0].with.name, "Contact 1");
    assert!(mixed.phones[0].contact);
}
