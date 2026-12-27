//! Answering by text: what's written goes as written, from the DSP's phone, under whoever wrote
//! it on the page, as much as a text carries; one that fails leaves the conversation waiting, and
//! Retry sends it again. Neither goes to a work phone that isn't the driver's alone now, even as it
//! changed hands once it was asked for, nor once its writer's access ended, each checked in the
//! write that queues it. For two hours after the stop, a driver is answered at the work phone they
//! had then. Retry sends a text again only from the conversation it was queued in. A picture added
//! for one keeps nothing once its adder's access ended while its bytes came.
use super::*;
use crate::ConversationState;
use crate::backend::{
    changes::ChangeStore,
    phone::{
        model::{EXPIRY_MS, PHONE_OFFLINE, Status},
        storage::{DeviceStore, FileStore, TextStore as PhoneTextStore},
    },
    support::{
        self, at, filed, moved, phoned, phones, read_live, reported, saved, switch, texted, today,
    },
    texts::{
        filing::{expire, watch_live_day},
        live_day::AFTER_STOP_MS,
        model::TextStatus,
        reading,
        reading::one,
        storage::TextStore,
    },
};
use axum::body::Bytes;
use dispatch_core::{Changes, db::now, server::http::upload::Upload};
use futures_util::{FutureExt, StreamExt, stream};
use jiff::tz::TimeZone;

/// Thirty minutes, in milliseconds.
const HALF_HOUR_MS: i64 = 30 * 60 * 1000;

/// Avery, A1, has the work phone 0101 today, as live route data reads it, until the stop at `stop`,
/// as Communications first sees it, and the day is saved with it theirs.
async fn stopped_at(state: &Arc<State>, dsp: &str, stop: i64) {
    let day = today(state, dsp).await.1;
    let avery = &[("A1", "2065550101")];
    phoned(
        state,
        dsp,
        Some(&day.to_string()),
        phones(avery),
        Vec::new(),
    )
    .await;
    read_live(dsp, None, Vec::new());
    watch_live_day(state, dsp, stop).await.unwrap();
    phoned(state, dsp, None, Vec::new(), vec![saved(day, avery)]).await;
}

#[tokio::test]
async fn an_answer_that_failed_leaves_it_waiting_and_retry_sends_it_again() {
    let (_root, state, dsp) = support::started();
    let asked = texted(
        &state,
        &dsp,
        "+12535550177",
        "Can I swap Saturday?",
        now() - 60_000,
    )
    .await;
    let (at, id) = (dsp.clone(), asked.clone());
    let conversation = state
        .read(move |db| Ok(db.communications_text(&at, &id)?.unwrap().conversation))
        .await
        .unwrap()
        .expect("filed");
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let state_of = || {
        let (shared, at, id) = (state.clone(), dsp.clone(), conversation.clone());
        state.read(move |db| Ok(one(db, &shared, &at, None, &id)?.state))
    };

    let (at, text) = (dsp.clone(), asked.clone());
    let device = state
        .read(move |db| Ok(db.phones_text(&at, &text)?.unwrap().phone))
        .await
        .unwrap();
    let mut listener = phone::live::listen(&state, &dsp, &device);
    let mut duplicate = phone::live::listen(&state, &dsp, &device);
    let mut unrelated = phone::live::listen(&state, &dsp, "another-device");
    let mut other_dsp = phone::live::listen(&state, "another-dsp", &device);

    // The phone fails to send it: the answer shows so, why, under who wrote it, and it still
    // waits.
    let answer = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Perfect, thank you!",
        (&[], None),
    )
    .await
    .unwrap();
    assert!(listener.changed().now_or_never().is_some());
    assert!(duplicate.changed().now_or_never().is_some());
    assert!(unrelated.changed().now_or_never().is_none());
    assert!(other_dsp.changed().now_or_never().is_none());
    let sent = support::sent(&state, &dsp).await;
    assert_eq!(
        sent,
        [(
            "+12535550177".to_owned(),
            "Perfect, thank you!".to_owned(),
            c.acting.id.clone()
        )]
    );
    reported(&state, &dsp, &answer.id, Status::Failed).await;
    let (shared, at, id) = (state.clone(), dsp.clone(), answer.id.clone());
    let failed = state
        .read(move |db| reading::message(db, &shared, &at, None, &id))
        .await
        .unwrap();
    assert_eq!(
        (
            failed.status,
            failed.error.as_deref(),
            failed.sender.unwrap().name.as_str()
        ),
        (
            Some(TextStatus::Failed),
            Some("No service"),
            "Platform support"
        )
    );
    assert_eq!(state_of().await.unwrap(), ConversationState::Waiting);

    // Retry chooses again inside its write. Replace the failed attempt's phone, so waking
    // the original attempt's device or a post-write guess cannot satisfy this assertion.
    let (at, old_device) = (dsp.clone(), device.clone());
    let replacement = filing::changing(&state, &dsp, move |db| {
        let replacement = phone::support::paired(db, &at, "retry-key", "2065550101");
        db.phones_seen(&at, &replacement.id, now())?;
        let (_, failed) = db.phones_remove(&at, None, &old_device, now())?;
        Ok((replacement.id, failed))
    })
    .await
    .unwrap();
    let mut retried = phone::live::listen(&state, &dsp, &replacement);
    // Sent again, it's on its way: an answer.
    let again = retry(&state, &c, support::OWN, &conversation, &failed.id)
        .await
        .unwrap();
    assert!(retried.changed().now_or_never().is_some());
    assert!(listener.changed().now_or_never().is_none());
    assert!(duplicate.changed().now_or_never().is_none());
    assert!(unrelated.changed().now_or_never().is_none());
    assert!(other_dsp.changed().now_or_never().is_none());
    assert_eq!(
        (again.id, again.status, again.error),
        (failed.id, Some(TextStatus::Waiting), None)
    );
    assert_eq!(state_of().await.unwrap(), ConversationState::Responded);
    // Another conversation's text isn't this one's to send again.
    let elsewhere = texted(&state, &dsp, "+14255550199", "Hi", now()).await;
    let refused = retry(&state, &c, support::OWN, &conversation, &elsewhere).await;
    assert_eq!(
        refused.unwrap_err().code,
        "communications_message_not_found"
    );
}

#[tokio::test]
async fn an_answer_its_offline_phone_never_came_for_fails_as_it_expires_and_it_waits_again_unless_disabled()
 {
    let (_root, state, dsp) = support::started();
    let asked = texted(&state, &dsp, "+12535550177", "Which door?", now() - 60_000).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let state_of = || {
        let (shared, at, id) = (state.clone(), dsp.clone(), conversation.clone());
        state.read(move |db| Ok(one(db, &shared, &at, None, &id)?.state))
    };

    // Queued on the phone, which never checks in again, it's an answer until it expires.
    let answer = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Door 3",
        (&[], None),
    )
    .await
    .unwrap();
    assert_eq!(state_of().await.unwrap(), ConversationState::Responded);
    // Disabled as the minute's upkeep came to it, nothing of it changes until it's enabled.
    let status = |status: &'static str| {
        let at = dsp.clone();
        state.write(Changes::Everything, move |db| {
            dispatch_core::testing::set_dsp_status(db, &at, status)
        })
    };
    status("suspended").await.unwrap();
    let refused = expire(&state, &dsp, now() + EXPIRY_MS).await;
    assert_eq!(refused.unwrap_err().code, "dsp_unavailable");
    assert_eq!(state_of().await.unwrap(), ConversationState::Responded);
    status("active").await.unwrap();
    expire(&state, &dsp, now() + EXPIRY_MS).await.unwrap();
    let (at, id) = (dsp.clone(), answer.id.clone());
    let failed = state
        .read(move |db| Ok(db.communications_text(&at, &id)?.unwrap()))
        .await
        .unwrap();
    assert_eq!(
        (failed.status, failed.error.as_deref()),
        (Some(TextStatus::Failed), Some(PHONE_OFFLINE))
    );
    assert_eq!(state_of().await.unwrap(), ConversationState::Waiting);
}

#[tokio::test]
async fn retry_refuses_a_drivers_answer_once_the_work_phone_it_went_to_is_not_theirs_as_it_goes() {
    let (_root, state, dsp) = support::started();
    let (_, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery has 0101 and texts; the answer through it fails.
    let avery = phones(&[("A1", "2065550101")]);
    phoned(&state, &dsp, Some(&today), avery, Vec::new()).await;
    let asked = texted(&state, &dsp, "+12065550101", "Which van?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let failed = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Van 214",
        (&[], None),
    )
    .await
    .unwrap();
    reported(&state, &dsp, &failed.id, Status::Failed).await;
    let retried = || retry(&state, &c, support::OWN, &conversation, &failed.id);

    // Once Retry is asked for, a read shows Avery with 0202 and Blake with 0101, before filing
    // hears of it: it would reach Blake.
    let handed = phones(&[("A1", "2065550202"), ("B2", "2065550101")]);
    read_live(&dsp, Some(&today), handed);
    assert_eq!(
        retried().await.unwrap_err().code,
        "communications_work_phone_changed"
    );
    // The next shows 0101 as both Avery's and Blake's latest: it's neither's alone.
    let both = phones(&[("A1", "2065550101"), ("B2", "2065550101")]);
    read_live(&dsp, Some(&today), both);
    assert_eq!(
        retried().await.unwrap_err().code,
        "communications_no_work_phone"
    );
    // Then the day stopped two and a half hours ago, saved with 0101 Avery's again: the two hours
    // after are over, and Avery has no work phone now.
    read_live(&dsp, None, Vec::new());
    watch_live_day(&state, &dsp, now() - AFTER_STOP_MS - HALF_HOUR_MS)
        .await
        .unwrap();
    let theirs = saved(day, &[("A1", "2065550101")]);
    phoned(&state, &dsp, None, Vec::new(), vec![theirs]).await;
    assert_eq!(
        retried().await.unwrap_err().code,
        "communications_no_work_phone"
    );
    let (at_dsp, id) = (dsp.clone(), failed.id.clone());
    let kept = state
        .read(move |db| db.communications_text(&at_dsp, &id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (kept.conversation, kept.status),
        (Some(conversation.clone()), Some(TextStatus::Failed)),
        "still Avery's, and never sent again"
    );
}

#[tokio::test]
async fn an_answer_goes_to_the_work_phone_its_driver_has_as_it_is_queued() {
    let (_root, state, dsp) = support::started();
    let (_, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery has 0101 and texts.
    let avery = phones(&[("A1", "2065550101")]);
    phoned(&state, &dsp, Some(&today), avery, Vec::new()).await;
    let asked = texted(&state, &dsp, "+12065550101", "Which van?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;

    // Once the answer is asked for, a read shows Avery with 0202 and Blake with 0101, before
    // filing hears of it: it reaches Avery, never Blake.
    let handed = phones(&[("A1", "2065550202"), ("B2", "2065550101")]);
    read_live(&dsp, Some(&today), handed);
    send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Van 214",
        (&[], None),
    )
    .await
    .unwrap();
    let went: Vec<String> = support::sent(&state, &dsp)
        .await
        .into_iter()
        .map(|(to, _, _)| to)
        .collect();
    assert_eq!(went, ["+12065550202"], "nothing went to Blake");
}

#[tokio::test]
async fn an_answer_never_goes_once_its_writers_access_ended_as_it_goes() {
    let (_root, state, dsp) = support::started();
    let asked = texted(&state, &dsp, "+12535550177", "Can I swap Saturday?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    // Communications goes off for the DSP once the answer is asked for, and with it their
    // permission: refused, nothing goes.
    switch(&state, &dsp, "communications", false).await;
    let refused = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Swap it",
        (&[], None),
    )
    .await;
    assert_eq!(refused.unwrap_err().code, "permission_denied");
    assert!(support::sent(&state, &dsp).await.is_empty(), "nothing went");
}

/// `bytes` as a picture of a PNG, the upload's last chunk coming once `last` is done.
async fn picture(bytes: &'static [u8], last: impl Future<Output = ()> + Send + 'static) -> Upload {
    let first = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(&bytes[..1]))]);
    let rest = stream::once(async move {
        last.await;
        Ok(Bytes::from_static(&bytes[1..]))
    });
    Upload::streamed(bytes.len() as u64, u64::MAX, first.chain(rest))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_picture_keeps_nothing_once_its_adders_access_ended_while_its_bytes_came() {
    let (_root, state, dsp) = support::started();
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let photo = picture(b"door", async {}).await;
    let kept = upload(&state, &c, support::OWN, "door.png", "image/png", photo)
        .await
        .unwrap();
    // Communications goes off for the DSP while the next one's bytes come, and with it their
    // permission: refused, the phone side keeps none of it.
    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let off = async move { switch(&shared, &at_dsp, "communications", false).await };
    let photo = picture(b"dock", off).await;
    let refused = upload(&state, &c, support::OWN, "dock.png", "image/png", photo).await;
    assert_eq!(refused.unwrap_err().code, "permission_denied");
    let at_dsp = dsp.clone();
    let bytes = state
        .read(move |db| db.phones_kept_bytes(&at_dsp))
        .await
        .unwrap();
    assert_eq!(bytes.len(), 1, "only the first's: {bytes:?}");
    let (at_dsp, id) = (dsp.clone(), kept.id.clone());
    let first = state
        .read(move |db| db.phones_file(&at_dsp, &id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.file.sha256.as_deref(), Some(bytes[0].as_str()));
}

#[tokio::test]
async fn an_answer_carries_as_much_as_a_text_does_not_what_slacks_does() {
    let (_root, state, dsp) = support::started();
    let asked = texted(&state, &dsp, "+12535550177", "Can I swap Saturday?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let mut pictures = Vec::new();
    for _ in 0..11 {
        let photo = picture(b"png", async {}).await;
        let added = upload(&state, &c, support::OWN, "door.png", "image/png", photo).await;
        pictures.push(added.unwrap().id);
    }
    let answer = |written: String, photos: &[String]| {
        let (state, c, conversation, photos) = (&state, &c, &conversation, photos.to_vec());
        async move {
            send(
                state,
                c,
                support::OWN,
                conversation,
                &written,
                (&photos, None),
            )
            .await
            .map(|sent| sent.text)
            .map_err(|refused| refused.code)
        }
    };

    // A text carries 10,000 characters, where a Slack message carries 3,000, and ten pictures.
    let most = "a".repeat(10_000);
    let refused = Err("invalid_input".to_owned());
    assert_eq!(answer(format!("{most}a"), &[]).await, refused);
    assert_eq!(answer(String::new(), &pictures).await, refused);
    assert_eq!(answer(most.clone(), &[]).await, Ok(most));
    assert!(answer(String::new(), &pictures[..10]).await.is_ok());
    assert_eq!(
        support::sent(&state, &dsp).await.len(),
        2,
        "only those within a text's limits went"
    );
}

#[tokio::test]
async fn a_drivers_answer_goes_to_the_work_phone_they_had_at_the_stop_for_two_hours_after_it() {
    let (_root, state, dsp) = support::started();
    let stop = now() - HALF_HOUR_MS;
    stopped_at(&state, &dsp, stop).await;
    let asked = texted(&state, &dsp, "+12065550101", "Locked out of the van", now()).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let phone = || {
        let (shared, at, id) = (state.clone(), dsp.clone(), conversation.clone());
        state.read(move |db| {
            let opened = reading::opened(db, &shared, &at, None, &id, None)?;
            Ok(opened.today.and_then(|today| today.phone))
        })
    };

    // Half an hour after the stop, the page has the box, and the answer goes to 0101.
    assert_eq!(phone().await.unwrap().as_deref(), Some("+12065550101"));
    send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Spare key at the desk",
        (&[], None),
    )
    .await
    .unwrap();
    let went: Vec<String> = support::sent(&state, &dsp)
        .await
        .into_iter()
        .map(|(to, _, _)| to)
        .collect();
    assert_eq!(went, ["+12065550101"]);
    // Answered, it doesn't wait; still, as the two hours end, a page with it open hears the phone go.
    let at = dsp.clone();
    let before = state
        .read(move |db| db.communications_revision(&at, None))
        .await
        .unwrap();
    watch_live_day(&state, &dsp, stop + AFTER_STOP_MS)
        .await
        .unwrap();
    let at = dsp.clone();
    let (changed, _) = state
        .read(move |db| db.communications_changed_since(&at, None, before))
        .await
        .unwrap();
    assert!(changed.unwrap().contains(&conversation));

    // Two and a half hours after it, Avery has no work phone to be answered at.
    stopped_at(&state, &dsp, now() - AFTER_STOP_MS - HALF_HOUR_MS).await;
    assert_eq!(phone().await.unwrap(), None);
    let refused = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Still there?",
        (&[], None),
    )
    .await;
    assert_eq!(refused.unwrap_err().code, "communications_no_work_phone");
}

#[tokio::test]
async fn a_delayed_stop_uses_the_last_live_assignment_and_never_extends_replies() {
    let (_root, state, dsp) = support::started();
    let day = today(&state, &dsp).await.1.to_string();
    let before = saved(&day, &[("A1", "2065550202"), ("B2", "2065550101")]);
    phoned(
        &state,
        &dsp,
        Some(&day),
        phones(&[("A1", "2065550101")]),
        vec![before],
    )
    .await;
    support::routed(
        &dsp,
        vec![support::route(&day, "A1", "CX1", "VIN1", 10, now())],
    );
    let stop = now() - HALF_HOUR_MS;
    support::stop_live(&dsp, stop);
    // Dispatch Phone sees the stop late. Today's Routes must be closed, even with a retained read.
    watch_live_day(&state, &dsp, now()).await.unwrap();
    let asked = texted(&state, &dsp, "+12065550101", "Keys?", now()).await;
    let conversation = filed(&state, &dsp, &asked).await;
    assert_eq!(conversation.driver.as_ref().unwrap().1, "A1");
    let (shared, at, id) = (state.clone(), dsp.clone(), conversation.id.clone());
    let opened = state
        .read(move |db| {
            assert!(live_day::LiveDay::read(db, &at)?.is_none());
            let end = stop + AFTER_STOP_MS;
            assert!(live_day::waits_from(db, &at, end - 1)?.is_some());
            assert_eq!(live_day::waits_from(db, &at, end)?, None);
            assert!(live_day::Stopped::read(db, &at, end)?.is_none());
            reading::opened(db, &shared, &at, None, &id, None)
        })
        .await
        .unwrap();
    assert!(!opened.working);
    let shown = opened.today.unwrap();
    assert_eq!(shown.route.as_deref(), Some("CX1"));
    assert_eq!(shown.phone.as_deref(), Some("+12065550101"));
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let answer = send(
        &state,
        &c,
        support::OWN,
        &conversation.id,
        "Desk",
        (&[], None),
    )
    .await
    .unwrap();
    assert_eq!(filed(&state, &dsp, &answer.id).await.id, conversation.id);
    assert_eq!(support::sent(&state, &dsp).await[0].0, "+12065550101");

    // The saved phone cannot revive an expired reply window.
    support::stop_live(&dsp, now() - AFTER_STOP_MS - HALF_HOUR_MS);
    let refused = send(
        &state,
        &c,
        support::OWN,
        &conversation.id,
        "Hello?",
        (&[], None),
    )
    .await;
    assert_eq!(refused.unwrap_err().code, "communications_no_work_phone");
}

#[tokio::test]
async fn retry_refuses_a_text_moved_with_its_work_phone_to_another_drivers_conversation() {
    let (_root, state, dsp) = support::started();
    let (_, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // Avery has 0101 and texts; the answer through it fails.
    phoned(
        &state,
        &dsp,
        Some(&today),
        phones(&[("A1", "2065550101")]),
        Vec::new(),
    )
    .await;
    let asked = texted(&state, &dsp, "+12065550101", "Which van?", now()).await;
    let avery = filed(&state, &dsp, &asked).await.id;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let failed = send(&state, &c, support::OWN, &avery, "Van 214", (&[], None))
        .await
        .unwrap();
    reported(&state, &dsp, &failed.id, Status::Failed).await;

    // The phone is handed to Blake: the day's texts with it, the failed answer among them, are
    // Blake's now, which the page shows without Retry, and Retry there is refused.
    phoned(
        &state,
        &dsp,
        Some(&today),
        phones(&[("B2", "2065550101")]),
        Vec::new(),
    )
    .await;
    let blake = filed(&state, &dsp, &failed.id).await.id;
    assert_ne!(blake, avery);
    let (shared, at, id) = (state.clone(), dsp.clone(), failed.id.clone());
    let shown = state
        .read(move |db| reading::message(db, &shared, &at, None, &id))
        .await
        .unwrap();
    assert!(shown.moved);
    let refused = retry(&state, &c, support::OWN, &blake, &failed.id).await;
    assert_eq!(refused.unwrap_err().code, "communications_text_moved");
    assert!(
        support::sent(&state, &dsp).await.is_empty(),
        "never sent again"
    );
}

#[tokio::test]
async fn an_answer_after_midnight_in_the_two_hours_after_a_late_stop_is_the_drivers_it_answers() {
    let (_root, state, dsp) = support::started();
    // The DSP's clocks show a few minutes past midnight now, whatever the hour where the test runs.
    let hour = i32::from(TimeZone::UTC.to_datetime(jiff::Timestamp::now()).hour());
    let ahead = if hour <= 12 { -hour } else { 24 - hour };
    let zone = dispatch_core::foundation::clock::zone(&match ahead {
        0 => "Etc/GMT".to_owned(),
        _ if ahead > 0 => format!("Etc/GMT-{ahead}"),
        _ => format!("Etc/GMT+{}", -ahead),
    })
    .unwrap();
    moved(&state, &dsp, &zone).await;
    let yesterday = today(&state, &dsp).await.1.yesterday().unwrap();
    let (late, stop) = (at(&zone, yesterday, 23, 0), at(&zone, yesterday, 23, 30));

    // Yesterday, Avery had 0101 and texted at 11 PM, unanswered as the day stopped at 11:30.
    let avery = &[("A1", "2065550101")];
    read_live(&dsp, Some(&yesterday.to_string()), phones(avery));
    support::start_live(&dsp, at(&zone, yesterday, 9, 0));
    watch_live_day(&state, &dsp, late).await.unwrap();
    let asked = texted(&state, &dsp, "+12065550101", "Locked out of the van", late).await;
    let conversation = filed(&state, &dsp, &asked).await.id;
    // The stop hasn't been heard yet, and there is no historical collection.
    support::stop_live(&dsp, stop);
    support::failing(&dsp, true);

    // Answered after midnight, the answer goes to 0101, in Avery's conversation, which waits no
    // more.
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let answer = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Spare key at the desk",
        (&[], None),
    )
    .await
    .unwrap();
    assert_eq!(filed(&state, &dsp, &answer.id).await.id, conversation);
    let (shared, at_dsp, id) = (state.clone(), dsp.clone(), conversation.clone());
    let standing = state
        .read(move |db| Ok(one(db, &shared, &at_dsp, None, &id)?.state))
        .await
        .unwrap();
    assert_eq!(standing, ConversationState::Responded);

    // The next shift clears yesterday before its first read is kept. Even inside the two
    // hours, Avery's earlier assignment in history must not become the reply destination.
    watch_live_day(&state, &dsp, now()).await.unwrap();
    support::failing(&dsp, false);
    phoned(
        &state,
        &dsp,
        None,
        Vec::new(),
        vec![saved(yesterday, &[("A1", "2065550202")])],
    )
    .await;
    let refused = send(
        &state,
        &c,
        support::OWN,
        &conversation,
        "Did you get it?",
        (&[], None),
    )
    .await;
    assert_eq!(refused.unwrap_err().code, "communications_no_work_phone");
    assert_eq!(support::sent(&state, &dsp).await.len(), 1);
}

#[tokio::test]
async fn retry_refuses_an_answer_filed_as_it_went_in_another_conversation_than_it_was_written_in() {
    let (_root, state, dsp) = support::started();
    let (_, day) = today(&state, &dsp).await;
    let today = day.to_string();
    // 0101 was Blake's work phone yesterday; today nobody has it yet, and it texts: its own.
    let yesterday = saved(day.yesterday().unwrap(), &[("B2", "2065550101")]);
    phoned(&state, &dsp, Some(&today), Vec::new(), vec![yesterday]).await;
    let asked = texted(&state, &dsp, "+12065550101", "Whose van is 208?", now()).await;
    let own = filed(&state, &dsp, &asked).await.id;

    // A read gives it Avery, while its own conversation is still open: an answer written there goes
    // to 0101, filed as it goes under Avery.
    phoned(
        &state,
        &dsp,
        Some(&today),
        phones(&[("A1", "2065550101")]),
        Vec::new(),
    )
    .await;
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let failed = send(
        &state,
        &c,
        support::OWN,
        &own,
        "Ask at the desk",
        (&[], None),
    )
    .await
    .unwrap();
    reported(&state, &dsp, &failed.id, Status::Failed).await;
    let avery = filed(&state, &dsp, &failed.id).await.id;
    assert_ne!(avery, own);

    // Shown moved in Avery's conversation, where Retry is refused.
    let (shared, at_dsp, id) = (state.clone(), dsp.clone(), failed.id.clone());
    let shown = state
        .read(move |db| reading::message(db, &shared, &at_dsp, None, &id))
        .await
        .unwrap();
    assert!(shown.moved);
    let refused = retry(&state, &c, support::OWN, &avery, &failed.id).await;
    assert_eq!(refused.unwrap_err().code, "communications_text_moved");
}
