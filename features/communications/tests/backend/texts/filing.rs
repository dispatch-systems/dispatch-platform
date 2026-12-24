//! Filing texts: a number's in its own conversation, with whoever Driver Match has it for, else
//! the name the DSP saved for it, else the number; a work phone's under the driver whose latest
//! phone it is the day each was written, today's or a saved day's, and a day's again as its route
//! data changes, both ways, while Routes can read the day, and only then: never as how one went
//! changes, nor while Routes is off; a blocked number's out of the list, never waiting on what it
//! sent while blocked. A driver's conversation changes as their work phone does, and only then. A
//! text that can't be filed as it comes is kept, and filed by the next upkeep, which writes nothing
//! while nothing waits or moves, else, ten minutes on, under its number; a day whose filing again
//! failed is filed again by the upkeep until it's done, though Routes was off meanwhile.
use super::{MAINTENANCE, UNFILED_MS, overdue, unfiled};
use crate::backend::{
    changes::ChangeStore,
    inbox,
    model::{ConversationKind, PAGE},
    phone::{
        self,
        model::{By, Outgoing, Status},
        outbox,
        storage::{DeviceStore, MOST_TEXTS, Reported, TextStore as _},
    },
    storage::DOMAIN,
    support::{
        self, DRIVERS, at, cached, failing, filed, moved, phoned, phones, route, routed, saved,
        started, switch, texted, today, unwritten,
    },
    texts::{contacts, reading, reply, storage::TextStore},
};
use crate::{Communications, ConversationState};
use dispatch_core::{
    Changes, State,
    db::now,
    manifest::people::{Person, PersonRole},
};
use dispatch_routes_contract::DayPhones;
use std::{collections::BTreeMap, sync::Arc};

/// The page's list as the member `me` reads it.
async fn listed(state: &Arc<State>, dsp: &str) -> Communications {
    let (shared, dsp) = (state.clone(), dsp.to_owned());
    state
        .read(move |db| inbox::overview(db, &shared, &dsp, None, "me", None))
        .await
        .unwrap()
}
/// Blocks the number of the conversation `id`, as the member `me`, or unblocks it: whether it's
/// blocked now, and its state.
async fn block(
    state: &Arc<State>,
    dsp: &str,
    id: &str,
    blocked: bool,
) -> (bool, ConversationState) {
    let (shared, dsp, id) = (state.clone(), dsp.to_owned(), id.to_owned());
    let after = state
        .write(Changes::Everything, move |db| {
            contacts::block(db, &shared, &dsp, None, &id, "me", blocked)
        })
        .await
        .unwrap();
    (after.blocked, after.state)
}
/// Whose a driver's conversation is, by their ID of the stand-in's source.
fn driver(id: &str) -> Option<(String, String)> {
    Some((DRIVERS.as_str().to_owned(), id.to_owned()))
}
/// A driver Driver Match has the phone number `phone` for.
fn person(code: &str, name: &str, phone: &str) -> Person {
    Person {
        code: code.into(),
        name: name.into(),
        names: vec![name.into()],
        role: PersonRole::Driver,
        title: None,
        ids: BTreeMap::new(),
        emails: Vec::new(),
        phones: vec![phone.into()],
        added_phones: Vec::new(),
        confirmed: true,
        photo: None,
    }
}

#[tokio::test]
async fn a_numbers_texts_are_with_whom_driver_match_has_it_for_else_the_name_saved_else_the_number()
{
    let (_root, state, dsp) = started();
    support::know(
        &state,
        &dsp,
        vec![person("brianna", "Brianna Scott", "(253) 555-0177")],
        Vec::new(),
        Vec::new(),
    );
    let minute = 60_000;
    texted(
        &state,
        &dsp,
        "+12535550177",
        "Can I swap Saturday?",
        now() - 3 * minute,
    )
    .await;
    let lakeside = texted(
        &state,
        &dsp,
        "+14255550134",
        "Van 208 is ready",
        now() - 2 * minute,
    )
    .await;
    texted(
        &state,
        &dsp,
        "+14255550199",
        "Is this dispatch?",
        now() - minute,
    )
    .await;
    let lakeside = filed(&state, &dsp, &lakeside).await.id;
    let (shared, at) = (state.clone(), dsp.clone());
    state
        .write(Changes::Everything, move |db| {
            contacts::save_contact(db, &shared, &at, None, &lakeside, "Lakeside Fleet", "me")
        })
        .await
        .unwrap();

    let listed = listed(&state, &dsp).await;
    assert_eq!(listed.waiting, 3);
    let shown: Vec<_> = listed
        .conversations
        .iter()
        .map(|each| {
            (
                each.kind,
                each.with.name.as_str(),
                each.with.code.as_deref(),
                each.contact,
                each.state,
            )
        })
        .collect();
    use ConversationKind::Number;
    use ConversationState::Waiting;
    assert_eq!(
        shown,
        [
            (Number, "Brianna Scott", Some("brianna"), false, Waiting),
            (Number, "Lakeside Fleet", None, true, Waiting),
            (Number, "(425) 555-0199", None, false, Waiting),
        ]
    );
}

#[tokio::test]
async fn a_work_phones_texts_are_the_drivers_whose_latest_phone_it_is_that_day_today_or_a_saved_day()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let (now, then) = (
        |h, m| at(&zone, day, h, m),
        |h, m| at(&zone, yesterday, h, m),
    );
    // Today, as read live: Avery handed 0101 to Blake at noon and took 0105, so 0101 is Blake's
    // latest. Yesterday, as saved: 0101 was Casey's, and 0102, which no one has today, Dana's.
    phoned(
        &state,
        &dsp,
        Some(&day.to_string()),
        phones(&[("avery", "2065550105"), ("blake", "2065550101")]),
        vec![saved(
            yesterday,
            &[("casey", "2065550101"), ("dana", "2065550102")],
        )],
    )
    .await;
    let phone = "+12065550101";
    for (written, whose) in [
        // The whole day's, before the handover too.
        (now(6, 45), driver("blake")),
        (now(9, 0), driver("blake")),
        (now(13, 0), driver("blake")),
        (then(10, 0), driver("casey")),
    ] {
        let text = texted(&state, &dsp, phone, "Gate code?", written).await;
        let filed = filed(&state, &dsp, &text).await;
        assert_eq!((filed.kind, filed.driver), (ConversationKind::Work, whose));
    }
    // A work phone no one has today is still a work phone, the phone's own.
    let unheld = "+12065550102";
    let text = texted(&state, &dsp, unheld, "Who has the charger?", now(9, 0)).await;
    let filed = filed(&state, &dsp, &text).await;
    assert_eq!(
        (filed.kind, filed.driver, filed.number.as_deref()),
        (ConversationKind::Work, None, Some(unheld))
    );
    // Messaging lists none of them: they're Today's Routes', those waiting on the live day
    // counted, and yesterday's Casey's not, which is listed among the answered, as Recents lists
    // them.
    let listed = listed(&state, &dsp).await;
    assert!(
        listed
            .conversations
            .iter()
            .all(|each| each.kind == ConversationKind::Work)
    );
    assert_eq!(listed.waiting, 2);
    let answered: Vec<_> = listed
        .conversations
        .iter()
        .filter(|each| each.state != ConversationState::Waiting)
        .map(|each| each.last_at)
        .collect();
    assert_eq!(answered, vec![Some(then(10, 0))]);
}

/// A driver who ran a route on their own phone: route data named it their work phone that day, and
/// Driver Match has it as theirs. That day's texts are their work conversation's; any other day's
/// are their own number's, never a work phone nobody has.
#[tokio::test]
async fn a_drivers_own_number_route_data_once_named_a_work_phone_is_theirs_on_other_days() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let own = "+12065550103";
    support::know(
        &state,
        &dsp,
        vec![person("CASEY1", "Casey Diaz", own)],
        Vec::new(),
        Vec::new(),
    );
    phoned(
        &state,
        &dsp,
        Some(&day.to_string()),
        phones(&[("blake", "2065550101")]),
        vec![saved(yesterday, &[("casey", "2065550103")])],
    )
    .await;
    let then = texted(
        &state,
        &dsp,
        own,
        "Running late",
        at(&zone, yesterday, 10, 0),
    )
    .await;
    let filed_then = filed(&state, &dsp, &then).await;
    assert_eq!(
        (filed_then.kind, filed_then.driver),
        (ConversationKind::Work, driver("casey"))
    );
    let now = texted(
        &state,
        &dsp,
        own,
        "Can I work Sunday?",
        at(&zone, day, 9, 0),
    )
    .await;
    let filed_now = filed(&state, &dsp, &now).await;
    assert_eq!(
        (
            filed_now.kind,
            filed_now.driver,
            filed_now.number.as_deref()
        ),
        (ConversationKind::Number, None, Some(own))
    );
}

#[tokio::test]
async fn answered_work_conversations_are_listed_past_more_than_a_page_waiting_on_the_live_day() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    // Yesterday, as saved: Casey had 0101, and a page and one more drivers another work phone
    // each, none of them held today.
    let held: Vec<(String, String)> = (0..=PAGE)
        .map(|n| (format!("driver{n}"), format!("{}", 2_065_520_000 + n)))
        .chain([("casey".to_owned(), "2065550101".to_owned())])
        .collect();
    let of: Vec<(&str, &str)> = (held.iter())
        .map(|(driver, phone)| (driver.as_str(), phone.as_str()))
        .collect();
    let today = day.to_string();
    phoned(
        &state,
        &dsp,
        Some(&today),
        Vec::new(),
        vec![saved(yesterday, &of)],
    )
    .await;
    // Casey texted yesterday; each of the others' phones texts today, and waits.
    let back = at(&zone, yesterday, 18, 0);
    texted(&state, &dsp, "+12065550101", "Back at the station", back).await;
    for (n, (_, phone)) in held.iter().take(PAGE + 1).enumerate() {
        let written = at(&zone, day, 8, n as i8);
        texted(
            &state,
            &dsp,
            &format!("+1{phone}"),
            "Where do I park?",
            written,
        )
        .await;
    }
    // Every one is listed: those waiting, then Casey's, answered, on the first page of the rest.
    let listed = listed(&state, &dsp).await;
    assert_eq!(listed.waiting, PAGE + 1);
    let answered: Vec<_> = (listed.conversations.iter())
        .filter(|each| each.state != ConversationState::Waiting)
        .map(|each| each.last_at)
        .collect();
    assert_eq!((answered, listed.more_work), (vec![Some(back)], false));
}

#[tokio::test]
async fn a_phone_handed_to_another_driver_takes_the_days_conversation_with_it_both_ways() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery has 0101 and texts; their answer goes to it.
    let avery = phones(&[("avery", "2065550101")]);
    phoned(&state, &dsp, Some(&today), avery, Vec::new()).await;
    let asked = texted(
        &state,
        &dsp,
        "+12065550101",
        "Which van?",
        at(&zone, day, 8, 0),
    )
    .await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let answer = reply::send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Van 214",
        (&[], None),
    )
    .await
    .unwrap();
    assert_eq!(
        filed(&state, &dsp, &answer.id).await.driver,
        driver("avery")
    );

    // A read shows Blake with 0101 and Avery with 0202: the day's texts with 0101 are Blake's.
    let handed = phones(&[("avery", "2065550202"), ("blake", "2065550101")]);
    phoned(&state, &dsp, Some(&today), handed, Vec::new()).await;
    for text in [&asked, &answer.id] {
        assert_eq!(filed(&state, &dsp, text).await.driver, driver("blake"));
    }
}

#[tokio::test]
async fn todays_texts_both_ways_go_to_the_driver_whose_work_phone_it_is_once_live_route_data_shows_it()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    // Before the day's first live read, a phone no one has had yet texts: it's a number's.
    let asked = texted(
        &state,
        &dsp,
        "+12065550104",
        "Which van?",
        at(&zone, day, 6, 30),
    )
    .await;
    let number = filed(&state, &dsp, &asked).await;
    assert_eq!(number.kind, ConversationKind::Number);
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let answer = reply::send(&state, &c, support::OWN, &number.id, "Van 214", (&[], None))
        .await
        .unwrap();

    // The first live read shows Avery with it: both are theirs, and the number's conversation,
    // holding none, leaves the list.
    let avery = phones(&[("avery", "2065550104")]);
    phoned(&state, &dsp, Some(&day.to_string()), avery, Vec::new()).await;
    for text in [&asked, &answer.id] {
        assert_eq!(filed(&state, &dsp, text).await.driver, driver("avery"));
    }
    let listed = listed(&state, &dsp).await;
    assert!(listed.conversations.iter().all(|each| each.id != number.id));
}

#[tokio::test]
async fn a_drivers_texts_stay_theirs_as_how_one_went_changes_while_routes_is_off() {
    let (_root, state, dsp) = started();
    let (_, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery has 0101 and texts; the answer through it fails for want of service.
    let avery = phones(&[("A1", "2065550101")]);
    phoned(&state, &dsp, Some(&today), avery.clone(), Vec::new()).await;
    let asked = texted(&state, &dsp, "+12065550101", "Which van?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let answer = reply::send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Van 214",
        (&[], None),
    )
    .await
    .unwrap();
    support::reported(&state, &dsp, &answer.id, Status::Failed).await;

    // Routes goes off, and the phone then says the answer went after all: still Avery's.
    switch(&state, &dsp, "driving", false).await;
    switch(&state, &dsp, "live", false).await;
    support::reported(&state, &dsp, &answer.id, Status::Delivered).await;
    assert_eq!(filed(&state, &dsp, &answer.id).await.driver, driver("A1"));
    // What Avery texts meanwhile, nothing can tell whose, until Routes is on again and says.
    let meanwhile = texted(&state, &dsp, "+12065550101", "Thanks", now()).await;
    switch(&state, &dsp, "driving", true).await;
    switch(&state, &dsp, "live", true).await;
    phoned(&state, &dsp, Some(&today), avery, Vec::new()).await;
    for text in [&asked, &answer.id, &meanwhile] {
        assert_eq!(filed(&state, &dsp, text).await.driver, driver("A1"));
    }
}

#[tokio::test]
async fn todays_texts_go_to_the_driver_whose_work_phone_it_is_by_the_next_upkeep_though_none_heard_it()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let asked = texted(
        &state,
        &dsp,
        "+12065550104",
        "Which van?",
        at(&zone, day, 6, 30),
    )
    .await;
    assert_eq!(
        filed(&state, &dsp, &asked).await.kind,
        ConversationKind::Number
    );
    // The first live read shows Avery with it while Communications is off, so it hears nothing of
    // it.
    switch(&state, &dsp, "communications", false).await;
    let avery = phones(&[("avery", "2065550104")]);
    phoned(&state, &dsp, Some(&day.to_string()), avery, Vec::new()).await;
    switch(&state, &dsp, "communications", true).await;

    // The next upkeep files it under Avery, with no new text or read.
    (MAINTENANCE.run)(state.clone(), false).await;
    assert_eq!(filed(&state, &dsp, &asked).await.driver, driver("avery"));
}

#[tokio::test]
async fn a_text_marked_done_stays_done_filed_under_a_driver_whose_own_still_waits() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Live route data names no one with 0101. A text from it at 6:30, its number's, is marked done;
    // another at 8:00 is unanswered.
    phoned(&state, &dsp, Some(&today), Vec::new(), Vec::new()).await;
    let early = texted(
        &state,
        &dsp,
        "+12065550101",
        "Which van?",
        at(&zone, day, 6, 30),
    )
    .await;
    let number = filed(&state, &dsp, &early).await.id;
    let at_dsp = dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            db.mark_communications_text_done(&at_dsp, &number, "me", None)
        })
        .await
        .unwrap();
    texted(
        &state,
        &dsp,
        "+12065550101",
        "Tire light",
        at(&zone, day, 8, 0),
    )
    .await;

    // A read shows Avery with 0101: both are theirs, the 6:30 one still done, so they wait from
    // 8:00.
    let avery = phones(&[("A1", "2065550101")]);
    phoned(&state, &dsp, Some(&today), avery, Vec::new()).await;
    let avery = filed(&state, &dsp, &early).await;
    assert_eq!(avery.driver, driver("A1"));
    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let shown = state
        .read(move |db| reading::one(db, &shared, &at_dsp, None, &avery.id))
        .await
        .unwrap();
    assert_eq!(
        (shown.state, shown.waiting_since),
        (ConversationState::Waiting, Some(at(&zone, day, 8, 0)))
    );
}

#[tokio::test]
async fn a_text_dispatch_sent_filed_by_the_upkeep_is_under_whoever_at_the_dsp_sent_it() {
    let (_root, state, dsp) = started();
    // One of the DSP's own people, whom only its directory has.
    let at_dsp = dsp.clone();
    let sender = state
        .write(Changes::Everything, move |db| {
            db.create_user(
                Some(&at_dsp),
                "casey@example.test",
                "Casey",
                "Reed",
                "a-long-password-here",
            )
        })
        .await
        .unwrap();
    // Queued at the phone side alone, waiting to be filed, then filed by the upkeep.
    let outgoing = Outgoing {
        to: "+12535550177".into(),
        body: "Your shift moved to 9".into(),
        files: Vec::new(),
        gif: None,
        by: By::Member(sender.id),
        line: None,
    };
    let at_dsp = dsp.clone();
    let sent = state
        .write(Changes::Domain(dsp.clone(), DOMAIN), move |db| {
            outbox::send(db, &at_dsp, &outgoing, now())
        })
        .await
        .unwrap();
    unfiled(&state, &dsp).await.unwrap();
    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let message = state
        .read(move |db| reading::message(db, &shared, &at_dsp, None, &sent.id))
        .await
        .unwrap();
    assert_eq!(message.sender.unwrap().name, "Casey Reed");
}

#[tokio::test]
async fn a_saved_days_texts_go_to_the_driver_whose_work_phone_it_was_once_the_day_is_saved_after_them()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    // Yesterday where the DSP is; and a day long gone in Beirut, whose clocks went from midnight
    // to 01:00 that day, written in the hour after.
    let beirut = dispatch_core::foundation::clock::zone("Asia/Beirut").unwrap();
    let skipped = jiff::civil::date(2026, 3, 29);
    for (zone, day, phone, (hour, minute)) in [
        (zone, day.yesterday().unwrap(), "2065550101", (18, 0)),
        (beirut, skipped, "2065550102", (1, 30)),
    ] {
        moved(&state, &dsp, &zone).await;
        // The day's text, relayed late, comes before the day is saved: nothing says whose it is.
        let late = texted(
            &state,
            &dsp,
            &format!("+1{phone}"),
            "Dropped the keys at the station",
            at(&zone, day, hour, minute),
        )
        .await;
        assert_eq!(
            filed(&state, &dsp, &late).await.kind,
            ConversationKind::Number
        );

        // Saved with the phone Casey's: it's theirs.
        let casey = saved(day, &[("casey", phone)]);
        phoned(&state, &dsp, None, Vec::new(), vec![casey]).await;
        let filed = filed(&state, &dsp, &late).await;
        assert_eq!(
            (filed.kind, filed.driver),
            (ConversationKind::Work, driver("casey")),
            "{day}"
        );
    }
}

#[tokio::test]
async fn a_days_texts_stay_with_the_driver_whose_work_phone_it_was_once_routes_empties_it_unsaved()
{
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    // Yesterday, while live route data held it, Avery had 0101 and texted from it.
    let avery = phones(&[("avery", "2065550101")]);
    phoned(
        &state,
        &dsp,
        Some(&yesterday.to_string()),
        avery,
        Vec::new(),
    )
    .await;
    let written = at(&zone, yesterday, 16, 0);
    let text = texted(&state, &dsp, "+12065550101", "Back at the station", written).await;
    assert_eq!(filed(&state, &dsp, &text).await.driver, driver("avery"));

    // Emptied unsaved, as the next day's first read leaves it: still theirs.
    phoned(&state, &dsp, None, Vec::new(), Vec::new()).await;
    assert_eq!(filed(&state, &dsp, &text).await.driver, driver("avery"));
}

/// A text filed under a work phone nobody had, on a day Routes can't read, is its number's once
/// someone in Driver Match has the number, as the day is filed again.
#[tokio::test]
async fn a_text_under_a_work_phone_nobody_had_moves_to_its_number_once_someone_has_it_though_unread()
 {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let before = yesterday.yesterday().unwrap();
    // 0103 was Casey's work phone two days ago; yesterday can't be read.
    let unread = (yesterday.to_string(), DayPhones::Uncollected);
    let saved = vec![saved(before, &[("casey", "2065550103")]), unread.clone()];
    phoned(&state, &dsp, None, Vec::new(), saved).await;
    let own = "+12065550103";
    let text = texted(
        &state,
        &dsp,
        own,
        "Can I work Sunday?",
        at(&zone, yesterday, 9, 0),
    )
    .await;
    assert_eq!(
        filed(&state, &dsp, &text).await.kind,
        ConversationKind::Work
    );

    support::know(
        &state,
        &dsp,
        vec![person("CASEY1", "Casey Diaz", own)],
        Vec::new(),
        Vec::new(),
    );
    phoned(&state, &dsp, None, Vec::new(), vec![unread]).await;
    let moved = filed(&state, &dsp, &text).await;
    assert_eq!(
        (moved.kind, moved.driver, moved.number.as_deref()),
        (ConversationKind::Number, None, Some(own))
    );
}

/// A work phone nobody had, added to someone: the days it texted are filed again by the upkeep,
/// its texts then the number's, as the person's.
#[tokio::test]
async fn a_work_phone_nobody_had_added_to_someone_has_its_earlier_texts_moved_to_its_number() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let before = yesterday.yesterday().unwrap();
    // 0103 was Casey's work phone two days ago, and nobody's yesterday.
    let saved = vec![
        saved(before, &[("casey", "2065550103")]),
        saved(yesterday, &[("blake", "2065550101")]),
    ];
    phoned(&state, &dsp, None, Vec::new(), saved).await;
    let phone = "+12065550103";
    let text = texted(
        &state,
        &dsp,
        phone,
        "Who has the charger?",
        at(&zone, yesterday, 9, 0),
    )
    .await;
    let work = filed(&state, &dsp, &text).await;
    assert_eq!((work.kind, work.driver), (ConversationKind::Work, None));

    let mut avery = support::driver("AVERY1", "Avery Lopez", "A1");
    avery.phones = Vec::new();
    support::know(&state, &dsp, vec![avery], Vec::new(), Vec::new());
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let (shared, id) = (state.clone(), work.id.clone());
    state
        .write(Changes::Everything, move |db| {
            contacts::add_to_person(db, &shared, &c, &id, "AVERY1", true)
        })
        .await
        .unwrap();
    (MAINTENANCE.run)(state.clone(), false).await;
    let moved = filed(&state, &dsp, &text).await;
    assert_eq!(
        (moved.kind, moved.number.as_deref()),
        (ConversationKind::Number, Some(phone))
    );
}

#[tokio::test]
async fn a_saved_days_texts_stay_where_they_are_while_routes_cant_read_the_day() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    let (written, late) = (at(&zone, yesterday, 16, 0), at(&zone, yesterday, 17, 0));
    // Saved with Avery's phone 0101: yesterday's text from it is theirs.
    let avery = saved(yesterday, &[("avery", "2065550101")]);
    phoned(&state, &dsp, None, Vec::new(), vec![avery]).await;
    let text = texted(&state, &dsp, "+12065550101", "Back at the station", written).await;
    assert_eq!(filed(&state, &dsp, &text).await.driver, driver("avery"));

    // Routes can't read the day any more, as one whose phones aren't extracted, then one gone: the
    // text stays theirs, and one relayed late is its number's until the day can be read.
    for unread in [DayPhones::Unextracted, DayPhones::Uncollected] {
        let unread = (yesterday.to_string(), unread);
        phoned(&state, &dsp, None, Vec::new(), vec![unread]).await;
        assert_eq!(filed(&state, &dsp, &text).await.driver, driver("avery"));
    }
    let relayed = texted(&state, &dsp, "+12065550101", "Keys are in the box", late).await;
    let number = filed(&state, &dsp, &relayed).await;
    assert_eq!(
        (number.kind, number.driver),
        (ConversationKind::Number, None)
    );
}

#[tokio::test]
async fn a_blocked_numbers_conversation_leaves_the_list_and_never_waits_on_what_it_sent_while_blocked()
 {
    let (_root, state, dsp) = started();
    let minute = 60_000;
    let spam = "+18885550142";
    let first = texted(&state, &dsp, spam, "Win a cruise", now() - 3 * minute).await;
    let id = filed(&state, &dsp, &first).await.id;
    let (at, done) = (dsp.clone(), id.clone());
    state
        .write(Changes::Everything, move |db| {
            db.mark_communications_text_done(&at, &done, "me", None)
        })
        .await
        .unwrap();
    assert!(block(&state, &dsp, &id, true).await.0);
    texted(&state, &dsp, spam, "Last chance", now() + minute).await;
    let shown = listed(&state, &dsp).await;
    assert_eq!((shown.waiting, shown.conversations.len()), (0, 0));

    // Unblocked, it's listed again, done: what came while it was blocked doesn't wait. What
    // comes now does.
    assert_eq!(
        block(&state, &dsp, &id, false).await,
        (false, ConversationState::Done)
    );
    let shown = listed(&state, &dsp).await;
    assert_eq!((shown.waiting, shown.conversations.len()), (0, 1));
    let now_on = texted(&state, &dsp, spam, "Hello?", now() + 2 * minute).await;
    let waits = filed(&state, &dsp, &now_on).await;
    let written = state
        .read({
            let dsp = dsp.clone();
            move |db| Ok(db.communications_text(&dsp, &now_on)?.unwrap().at)
        })
        .await
        .unwrap();
    assert_eq!(waits.waiting_since, Some(written));
}

#[tokio::test]
async fn what_a_number_sent_while_blocked_never_alerts_once_it_is_unblocked() {
    let (_root, state, dsp) = started();
    let minute = 60_000;
    let number = "+14255550123";
    let asked = texted(
        &state,
        &dsp,
        number,
        "Can I swap Saturday?",
        now() - 3 * minute,
    )
    .await;
    let id = filed(&state, &dsp, &asked).await.id;
    block(&state, &dsp, &id, true).await;
    texted(&state, &dsp, number, "Never mind", now() - minute).await;
    block(&state, &dsp, &id, false).await;

    // Unblocked, it waits on what it sent before, and alerts with that.
    let (shared, at) = (state.clone(), dsp.clone());
    let waiting = state
        .read(move |db| inbox::waiting(db, &shared, &at, None))
        .await
        .unwrap();
    let latest: Vec<_> = waiting
        .latest
        .iter()
        .map(|each| (each.conversation_id.as_str(), each.message.text.as_str()))
        .collect();
    assert_eq!(latest, [(id.as_str(), "Can I swap Saturday?")]);
}

#[tokio::test]
async fn a_drivers_work_conversation_changes_as_their_work_phone_or_route_changes_with_no_text() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery drives CX14 today, with no work phone, and Blake CX15 with 0303; their conversations
    // are opened, empty.
    routed(
        &dsp,
        vec![
            route(
                &today,
                "A1",
                "CX14",
                "1FTVAN214",
                120,
                at(&zone, day, 9, 20),
            ),
            route(
                &today,
                "B1",
                "CX15",
                "1FTVAN215",
                110,
                at(&zone, day, 9, 20),
            ),
        ],
    );
    const BLAKES: (&str, &str) = ("B1", "2065550303");
    phoned(&state, &dsp, Some(&today), phones(&[BLAKES]), Vec::new()).await;
    let open = |driver: &'static str| {
        let (state, dsp) = (state.clone(), dsp.clone());
        async move {
            let shared = state.clone();
            state
                .write(Changes::Everything, move |db| {
                    contacts::open_driver(db, &shared, &dsp, driver)
                })
                .await
                .unwrap()
                .id
        }
    };
    let (avery, blake) = (open("A1").await, open("B1").await);
    // Which of their conversations a page with them open hears change, as the day's work phones
    // change.
    let heard = |of: &'static [(&'static str, &'static str)]| {
        let (state, dsp, today) = (state.clone(), dsp.clone(), today.clone());
        let (avery, blake) = (avery.clone(), blake.clone());
        async move {
            let at = dsp.clone();
            let before = state
                .read(move |db| db.communications_revision(&at, None))
                .await
                .unwrap();
            phoned(&state, &dsp, Some(&today), phones(of), Vec::new()).await;
            let (changed, _) = state
                .read(move |db| db.communications_changed_since(&dsp, None, before))
                .await
                .unwrap();
            let changed = changed.expect("within the changes kept");
            (changed.contains(&avery), changed.contains(&blake))
        }
    };

    assert_eq!(heard(&[("A1", "2065550101"), BLAKES]).await, (true, false));
    assert_eq!(heard(&[("A1", "2065550202"), BLAKES]).await, (true, false));
    // Routes shows Avery with none: they have none now, which a page with it open hears too.
    assert_eq!(heard(&[BLAKES]).await, (true, false));
    // Nothing changed: neither hears anything.
    assert_eq!(heard(&[BLAKES]).await, (false, false));
    // Routes takes Blake off CX15, and puts them back, their phone the same: each is heard, as
    // their Work chip shows only while they work.
    let averys = route(
        &today,
        "A1",
        "CX14",
        "1FTVAN214",
        120,
        at(&zone, day, 9, 20),
    );
    routed(&dsp, vec![averys.clone()]);
    assert_eq!(heard(&[BLAKES]).await, (false, true));
    let blakes = route(
        &today,
        "B1",
        "CX15",
        "1FTVAN215",
        110,
        at(&zone, day, 9, 20),
    );
    routed(&dsp, vec![averys, blakes]);
    assert_eq!(heard(&[BLAKES]).await, (false, true));
}

#[tokio::test]
async fn an_upkeep_with_nothing_to_file_or_expire_writes_nothing() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    // Avery has 0101 today, and texted on it, filed under them as it came.
    phoned(
        &state,
        &dsp,
        Some(&day.to_string()),
        phones(&[("A1", "2065550101")]),
        Vec::new(),
    )
    .await;
    texted(
        &state,
        &dsp,
        "+12065550101",
        "At the station",
        at(&zone, day, 9, 0),
    )
    .await;
    let kept = cached(&state, &dsp);
    unwritten(&state, (MAINTENANCE.run)(state.clone(), false)).await;
    assert!(kept(), "the DSP's cached reads were evicted");
}

#[tokio::test]
async fn texts_waiting_to_be_filed_are_each_filed_however_many_wait() {
    let (_root, state, dsp) = started();
    // More than a page of texts the phone side kept that wait to be filed, as an upgrade finds
    // those the old copy never read.
    let at_dsp = dsp.clone();
    let came = state
        .write(Changes::Everything, move |db| {
            let phone = db.phones_devices(&at_dsp, None)?.remove(0).id;
            let texts = (0..=MOST_TEXTS as i64)
                .map(|n| Reported {
                    client_id: format!("sms-{n}"),
                    direction: phone::model::Direction::In,
                    number: "+14255550134".into(),
                    body: "Van 208 is ready".into(),
                    at: now() - (n + 1) * 60_000,
                    files: Vec::new(),
                })
                .collect();
            Ok(db
                .phones_report(&at_dsp, &phone, texts)?
                .into_iter()
                .map(|kept| kept.id)
                .collect::<Vec<_>>())
        })
        .await
        .unwrap();
    // Filed a page at a time: each still kept, and in a conversation.
    unfiled(&state, &dsp).await.unwrap();
    let (at, asked) = (dsp.clone(), came.clone());
    let read = state
        .read(move |db| {
            let mut read = Vec::new();
            for id in &asked {
                read.extend(db.communications_text(&at, id)?);
            }
            Ok(read)
        })
        .await
        .unwrap();
    let kept: Vec<&String> = read.iter().map(|text| &text.id).collect();
    assert_eq!(kept, came.iter().collect::<Vec<_>>(), "each still kept");
    let unfiled: Vec<&str> = read
        .iter()
        .filter(|text| text.conversation.is_none())
        .map(|text| text.id.as_str())
        .collect();
    assert!(
        unfiled.is_empty(),
        "filed on while more remain: {unfiled:?}"
    );
}

#[tokio::test]
async fn a_text_that_cant_be_filed_as_it_comes_is_kept_waiting_and_the_next_upkeep_files_it() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    // Yesterday was saved with Avery's phone 0101; then reading a day's phones fails.
    let avery = saved(yesterday, &[("avery", "2065550101")]);
    phoned(&state, &dsp, None, Vec::new(), vec![avery]).await;
    failing(&dsp, true);

    // A text of yesterday's, relayed late, is kept: the phone hears it was, though it's filed
    // nowhere yet.
    let written = at(&zone, yesterday, 16, 0);
    let late = texted(&state, &dsp, "+12065550101", "Back at the station", written).await;
    let (at_dsp, id) = (dsp.clone(), late.clone());
    let kept = state
        .read(move |db| db.communications_text(&at_dsp, &id))
        .await
        .unwrap()
        .expect("kept");
    assert_eq!(kept.conversation, None);

    // Once the day can be read, the next upkeep files it under Avery.
    failing(&dsp, false);
    (MAINTENANCE.run)(state.clone(), false).await;
    assert_eq!(filed(&state, &dsp, &late).await.driver, driver("avery"));
}

#[tokio::test]
async fn a_saved_days_texts_go_where_they_belong_by_the_next_upkeep_once_filing_them_again_failed()
{
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    // Yesterday's text, relayed late before the day is saved, is its number's.
    let written = at(&zone, yesterday, 16, 0);
    let late = texted(&state, &dsp, "+12065550101", "Back at the station", written).await;
    assert_eq!(
        filed(&state, &dsp, &late).await.kind,
        ConversationKind::Number
    );

    // Routes says the day was saved with Avery's phone 0101, while reading it fails: it stays.
    failing(&dsp, true);
    let avery = saved(yesterday, &[("avery", "2065550101")]);
    phoned(&state, &dsp, None, Vec::new(), vec![avery]).await;
    assert_eq!(
        filed(&state, &dsp, &late).await.kind,
        ConversationKind::Number
    );

    // Once the day can be read, an upkeep while Routes is off says nothing of it; the next once it's
    // on again files it again, though nothing says it changed.
    failing(&dsp, false);
    switch(&state, &dsp, "driving", false).await;
    (MAINTENANCE.run)(state.clone(), false).await;
    switch(&state, &dsp, "driving", true).await;
    assert_eq!(
        filed(&state, &dsp, &late).await.kind,
        ConversationKind::Number
    );
    (MAINTENANCE.run)(state.clone(), false).await;
    assert_eq!(filed(&state, &dsp, &late).await.driver, driver("avery"));
}

#[tokio::test]
async fn a_text_that_cant_be_filed_for_ten_minutes_goes_under_its_number_until_its_day_can_be_read()
{
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    let yesterday = day.yesterday().unwrap();
    // Yesterday was saved with Avery's phone 0101; then reading a day's phones fails, and a text of
    // yesterday's, relayed late, waits to be filed.
    let avery = saved(yesterday, &[("avery", "2065550101")]);
    phoned(&state, &dsp, None, Vec::new(), vec![avery]).await;
    failing(&dsp, true);
    let written = at(&zone, yesterday, 16, 0);
    let late = texted(&state, &dsp, "+12065550101", "Back at the station", written).await;
    let unfiled = || {
        let (at_dsp, id) = (dsp.clone(), late.clone());
        let read = state.read(move |db| db.communications_text(&at_dsp, &id));
        async move { read.await.unwrap().expect("kept").conversation.is_none() }
    };

    // Not yet ten minutes on, it waits still; ten minutes on, it's the work phone's own.
    overdue(&state, &dsp, now() + UNFILED_MS - 60_000)
        .await
        .unwrap();
    assert!(unfiled().await);
    overdue(&state, &dsp, now() + UNFILED_MS).await.unwrap();
    let own = filed(&state, &dsp, &late).await;
    assert_eq!((own.kind, own.driver), (ConversationKind::Work, None));

    // Once the day can be read, the next upkeep files it under Avery.
    failing(&dsp, false);
    (MAINTENANCE.run)(state.clone(), false).await;
    assert_eq!(filed(&state, &dsp, &late).await.driver, driver("avery"));
}
