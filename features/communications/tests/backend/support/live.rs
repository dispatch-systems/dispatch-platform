//! The stand-in for Routes' `live_route_data`, while `live` is on: the day it holds, its routes and
//! each driver's latest work phone as read live, as a test says.
use super::{DRIVERS, Known, routes::driven};
use dispatch_core::{
    Result,
    db::Store,
    manifest::{Feature, feature, optional, people::Source},
};
use dispatch_routes_contract::{DayPhones, Driven, DriverPhone, LastRead, LiveRouteData, RouteDay};

pub(super) static LIVE: Feature = Feature {
    switch: optional("live", "Live", &[]),
    exposes: &[dispatch_core::expose!(
        dyn LiveRouteData,
        &STAND_IN,
        "live_route_data",
        "Today's routes as read live, as a test says.",
    )],
    ..feature("live")
};
struct Live;
static STAND_IN: Live = Live;
/// What it holds of each DSP.
static HELD: Known<Held> = Known::new();
/// The day it holds, its routes, and each driver's latest work phone.
#[derive(Default)]
struct Held {
    day: Option<String>,
    started_at: Option<i64>,
    stopped_at: Option<i64>,
    /// When the day changes during a read, what the first observations see.
    first_days: std::collections::VecDeque<Option<String>>,
    routes: Vec<RouteDay>,
    phones: Vec<DriverPhone>,
}

/// Has it answer `routes` as the live day's, as a live read leaves them, which Routes says nothing
/// of.
pub fn routed(dsp: &str, routes: Vec<RouteDay>) {
    HELD.of(dsp, |held| held.routes = routes);
}
/// Has it hold `day`, if any, with each driver's latest work phone `phones`, as a live read leaves
/// them, before Routes says so: the day it held before.
pub fn read_live(dsp: &str, day: Option<&str>, phones: Vec<DriverPhone>) -> Option<String> {
    HELD.of(dsp, |held| {
        held.phones = phones;
        held.started_at = None;
        held.stopped_at = None;
        std::mem::replace(&mut held.day, day.map(str::to_owned))
    })
}
/// Set the time of this day's first live read.
pub fn start_live(dsp: &str, at: i64) {
    HELD.of(dsp, |held| held.started_at = Some(at));
}
/// End the day without clearing its final read, as the live reader does.
pub fn stop_live(dsp: &str, at: i64) {
    HELD.of(dsp, |held| held.stopped_at = Some(at));
}
/// Each driver's latest work phone it holds, while it holds a day.
pub(super) fn phones(dsp: &str) -> Vec<DriverPhone> {
    HELD.of(dsp, |held| {
        held.phones
            .iter()
            .filter(|_| held.day.is_some())
            .cloned()
            .collect()
    })
}

impl LiveRouteData for Live {
    fn source(&self) -> Source {
        DRIVERS
    }
    fn last_read(&self, _: &Store, dsp: &str) -> Result<Option<LastRead>> {
        Ok(HELD.of(dsp, |held| {
            let day = held
                .first_days
                .pop_front()
                .unwrap_or_else(|| held.day.clone())?;
            Some(LastRead {
                day,
                started_at: held.started_at,
                stopped_at: held.stopped_at,
            })
        }))
    }
    /// The live day's routes, while it holds one.
    fn day(&self, _: &Store, dsp: &str) -> Result<Driven> {
        Ok(driven(HELD.of(dsp, |held| {
            held.routes
                .iter()
                .filter(|_| held.day.is_some())
                .cloned()
                .collect()
        })))
    }
    /// The live day's routes driven by `ids`.
    fn routes(&self, db: &Store, dsp: &str, ids: &[String], day: &str) -> Result<Driven> {
        let mut read = LiveRouteData::day(self, db, dsp)?;
        read.routes
            .retain(|route| route.day == day && ids.contains(&route.driver_id));
        Ok(read)
    }
    /// Each driver's latest work phone of the live day; `Uncollected` without one.
    fn day_phones(&self, _: &Store, dsp: &str, day: &str) -> Result<DayPhones> {
        Ok(
            match HELD.of(dsp, |held| held.day.as_deref() == Some(day)) {
                true => DayPhones::Read(phones(dsp)),
                false => DayPhones::Uncollected,
            },
        )
    }
}

#[tokio::test]
async fn the_overview_checks_the_day_again_for_page_size_and_waiting_headers() {
    use crate::backend::{
        inbox,
        model::{ConversationState, PAGE},
    };
    use dispatch_core::{State, testing};
    use rusqlite::params;

    super::install();
    let (_root, db, dsp) = testing::bootstrapped();
    let phone = super::pair_own(&db, &dsp, "+12065550100");
    let state = State::new(db.config.clone()).unwrap();
    let day = "2026-03-08";
    let at = dispatch_core::db::millis("2026-03-08T18:00:00Z").unwrap();
    let data = db.dsp(&dsp).unwrap();
    // One unanswered text, newer than a page and one more answered conversation.
    data.exec(
        "INSERT INTO communications_text_conversations(id,kind,source,driver_id,state,last_at) \
         VALUES ('new','work','drivers','A1','waiting',?)",
        [at],
    )
    .unwrap();
    data.exec(
        "INSERT INTO phones_texts \
         (id,device_id,direction,origin,number,body,at,change,conversation_id) \
         VALUES ('ask',?,'in','phone','+12065550101','Which van?',?,1,'new')",
        params![phone, at],
    )
    .unwrap();
    for i in 0..=PAGE {
        data.exec(
            "INSERT INTO communications_text_conversations(id,kind,source,driver_id,last_at) \
             VALUES (?1,'work','drivers',?1,?2)",
            params![format!("answered-{i}"), at - 1 - i as i64],
        )
        .unwrap();
    }
    let overview = || inbox::overview(&db, &state, &dsp, None, "me", None).unwrap();
    // Nothing waits at first. By the answered read the new text waits, so it takes one
    // more row to see that there is a second page.
    HELD.of(&dsp, |held| {
        held.first_days.push_back(None);
        held.day = Some(day.into());
    });
    let listed = overview();
    assert_eq!((listed.waiting, listed.conversations.len()), (0, PAGE));
    assert!(listed.more_work);

    // The selection, page size and answered list see yesterday. By the time the waiting
    // header is read it's today. The same driver waits, but only since today's text.
    data.exec(
        "INSERT INTO phones_texts \
         (id,device_id,direction,origin,number,body,at,change,conversation_id) \
         VALUES ('earlier',?,'in','phone','+12065550101','Keys?',?,2,'new')",
        params![
            phone,
            dispatch_core::db::millis("2026-03-07T18:00:00Z").unwrap()
        ],
    )
    .unwrap();
    HELD.of(&dsp, |held| {
        held.first_days = vec![Some("2026-03-07".to_owned()); 3].into();
    });
    let listed = overview();
    assert_eq!(listed.waiting, 1);
    assert_eq!(listed.conversations[0].waiting_since, Some(at));

    // When the day ends instead, the new text counts toward the page. Reading one extra
    // row would reach the malformed conversation beyond the lookahead.
    data.exec(
        "UPDATE communications_text_conversations SET waiting_since='bad' WHERE id=?",
        [format!("answered-{PAGE}")],
    )
    .unwrap();
    HELD.of(&dsp, |held| {
        held.first_days.push_back(held.day.take());
    });
    let listed = overview();
    assert_eq!(listed.waiting, 1);
    assert!(listed.more_work);
    // Still listed first, also answered, and no longer waiting in either header.
    for conversation in &listed.conversations[..2] {
        assert_eq!(conversation.id, "new");
        assert_eq!(
            (conversation.state, conversation.waiting_since),
            (ConversationState::Done, None)
        );
    }
}
