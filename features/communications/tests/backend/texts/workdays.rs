//! The line beginning each workday in a driver's work conversation: the route and van of each day
//! its texts were written, however far apart, and however many days the driver drove between.
use crate::api::types::Workday;
use crate::backend::{
    model::Reference,
    support::{self, at, driver, filed, phoned, route, saved, started, texted, today, van},
    texts::{reading, storage::TextStore},
    windows::{self, Request},
};
use dispatch_core::{Changes, testing};
use jiff::{ToSpan, civil::Date};

#[test]
fn workdays_validate_the_live_date_even_for_another_source_and_the_zone_even_without_texts() {
    let (_root, db, _state, dsp, _, conversation) = support::windows::fixture(1);
    let texts = db
        .communications_texts(&dsp, conversation.id(), None, 1)
        .unwrap();
    support::read_live(&dsp, Some("2026-02-30"), Vec::new());
    let read = |texts: &[_]| super::of(&db, &dsp, "other", "A1", texts, None);
    assert_eq!(read(&texts).unwrap_err().code, "invalid_date");

    testing::set_dsp(&db, &dsp, "Fixture Delivery", "america/los_angeles").unwrap();
    assert_eq!(read(&[]).unwrap_err().code, "invalid_timezone");
}

#[tokio::test]
async fn each_workday_shows_its_route_and_van_however_far_apart_and_however_many_days_between() {
    let (_root, state, dsp) = started();
    let (zone, day) = today(&state, &dsp).await;
    // Avery texted on 0101 four hundred days ago, a hundred and fifty days ago and yesterday, and
    // drove every day from the first, each in a van of its own, named by how many days in it is.
    let ago = |days: i64| day - days.days();
    let texted_on = [ago(400), ago(150), ago(1)];
    let driven: Vec<_> = ago(400)
        .series(1.day())
        .take_while(|each| *each < day)
        .enumerate()
        .map(|(n, each)| {
            let wave = at(&zone, each, 9, 0);
            route(
                &each.to_string(),
                "A1",
                &format!("CX{n}"),
                &format!("VIN{n}"),
                10,
                wave,
            )
        })
        .collect();
    let vans = ["0", "250", "399"].map(|n| van(&format!("VIN{n}"), n));
    support::know(
        &state,
        &dsp,
        vec![driver("avery", "Avery Diaz", "A1")],
        driven,
        vans.to_vec(),
    );
    let days = texted_on.map(|each| saved(each, &[("A1", "2065550101")]));
    phoned(&state, &dsp, None, Vec::new(), days.to_vec()).await;
    let mut text = String::new();
    for each in texted_on {
        text = texted(
            &state,
            &dsp,
            "+12065550101",
            "At the station",
            at(&zone, each, 9, 0),
        )
        .await;
    }
    let id = filed(&state, &dsp, &text).await.id;

    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let read_id = id.clone();
    let opened = state
        .read(move |db| reading::opened(db, &shared, &at_dsp, None, &read_id, None))
        .await
        .unwrap();
    let anchor = opened.messages.first().unwrap().ts.clone();
    let workdays = |days: Vec<Workday>| {
        days.into_iter()
            .map(|each| (each.day, each.route, each.van))
            .collect::<Vec<_>>()
    };
    let shown =
        |each: Date, n: &str| (each.to_string(), Some(format!("CX{n}")), Some(n.to_owned()));
    assert_eq!(
        workdays(opened.workdays),
        [
            shown(ago(400), "0"),
            shown(ago(150), "250"),
            shown(ago(1), "399")
        ]
    );
    // A historical selection and its separate latest seed need their own exact local days.
    // Keep the original sparse-day/route/van assertions above, then enlarge this same fixture.
    let yesterday = at(&zone, texted_on[2], 10, 0);
    let tail = at(&zone, day, 10, 0);
    let (shared, at_dsp, conversation, template) =
        (state.clone(), dsp.clone(), id.clone(), text.clone());
    let (page, near) = state.write(Changes::Everything, move |db| {
        let connection = db.dsp(&at_dsp)?;
        connection.transaction(|| {
            for n in 0..220 {
                connection.exec("INSERT INTO phones_texts(id,device_id,client_id,direction,origin,number, \
                    body,at,change,conversation_id) SELECT ?1,device_id,?1,'in','phone',number, 'Window \
                    history',?2,?3,conversation_id FROM phones_texts WHERE id=?4",
                    rusqlite::params![format!("workday-window-{n:06}"), if n<160 { yesterday } else { tail }, n, template])?;
            }
            crate::backend::changes::changed_conversation(&connection, &conversation)
        })?;
        let reference = Reference::Text(conversation);
        let around = |place| {
            windows::read(db, &shared, &at_dsp, None, &reference, Request::Anchor { place, leading: 0 })
        };
        Ok((around(anchor)?, around(format!("{tail}:workday-window-000210"))?))
    }).await.unwrap();
    assert_eq!((page.messages.len(), page.latest.len()), (150, 50));
    assert!(page.range.has_after);
    assert_eq!(
        page.workdays
            .iter()
            .map(|day| day.day.as_str())
            .collect::<Vec<_>>(),
        texted_on
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    assert!(page.context.previous.is_none());
    assert!(page.context.next.is_some());
    assert!(page.latest_context.previous.is_some());
    assert!(page.latest_context.next.is_none());

    // The window around a recent text reaches yesterday. Its last fifty are all from today.
    assert!(!near.range.has_after);
    assert_eq!(
        workdays(near.workdays),
        [shown(ago(1), "399"), (day.to_string(), None, None)]
    );
    for latest in [page.latest_workdays, near.latest_workdays] {
        assert_eq!(workdays(latest), [(day.to_string(), None, None)]);
    }

    // Today's first live read puts Avery back on CX0. Only the latest fifty are all live.
    let date = day.to_string();
    support::read_live(&dsp, Some(&date), Vec::new());
    support::routed(&dsp, vec![route(&date, "A1", "CX0", "VIN0", 10, tail)]);
    let reference = Reference::Text(id);
    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let live = state
        .read(move |db| windows::read(db, &shared, &at_dsp, None, &reference, Request::Latest))
        .await
        .unwrap();
    assert_eq!(workdays(live.latest_workdays), [shown(day, "0")]);
    assert_eq!(
        workdays(live.workdays),
        [shown(ago(1), "399"), shown(day, "0")]
    );
}
