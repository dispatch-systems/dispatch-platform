//! The texts automations send: each handed to the phone it was asked from once for its key, the earliest asked
//! first and no faster than a phone sends, and failed once no phone took it in time; filed where
//! its number's texts are, under its automation's name, answering nothing that waits there.
use super::*;
use crate::ConversationState;
use crate::backend::{
    phone::model::Status,
    support::{self, filed, started},
    texts::reading,
};
use crate::backend::phone::storage::Line;
use dispatch_core::{accounts::Context, db::now};

const DRIVER: &str = "+12535550177";

/// Asks for `body` to go to `DRIVER` for the Shift reminder, by `key`, at `at`, to be handed
/// within `wait` milliseconds.
async fn asked(state: &Arc<State>, dsp: &str, key: &str, body: &str, at: i64, wait: i64) {
    let (dsp, key, body) = (dsp.to_owned(), key.to_owned(), body.to_owned());
    state
        .run(move |db| {
            let from = support::paired_phone(db, &dsp)?;
            let text = Asked {
                key: &key,
                automation: "shift-reminder",
                name: "Shift reminder",
                from: &from,
                to: DRIVER,
                body: &body,
                until: at + wait,
            };
            ask(db, &dsp, &text, at)
        })
        .await
        .unwrap();
}
/// How the texts asked for by `keys` went.
async fn went(state: &Arc<State>, dsp: &str, keys: &[&str]) -> Vec<Outcome> {
    let (dsp, keys) = (dsp.to_owned(), keys.iter().map(|key| (*key).to_owned()));
    let keys: Vec<String> = keys.collect();
    let went = state
        .read(move |db| outcomes(db, &dsp, "shift-reminder", &keys))
        .await;
    went.unwrap().into_iter().map(|(_, went)| went).collect()
}
/// The text the one asked for by `key` became.
async fn text(state: &Arc<State>, dsp: &str, key: &str) -> String {
    let (dsp, key) = (dsp.to_owned(), key.to_owned());
    state
        .read(move |db| {
            db.dsp(&dsp)?.one_as::<(String,)>(
                "SELECT text_id FROM communications_automated_texts WHERE key=?",
                [key],
            )
        })
        .await
        .unwrap()
        .expect("handed")
        .0
}

#[tokio::test]
async fn a_text_asked_for_is_handed_once_at_a_phones_pace_and_fails_once_none_took_it_in_time() {
    let (_root, state, dsp) = started();
    let (at, minute) = (now(), 60 * 1000);
    // More than a pass hands, the first asked twice, the last to be handed within the minute.
    for index in 0..PARTS + 2 {
        let key = format!("run-1-{index:02}");
        let wait = if index > PARTS {
            minute / 2
        } else {
            10 * minute
        };
        asked(
            &state,
            &dsp,
            &key,
            "You're on tomorrow at 9:40",
            at + index as i64,
            wait,
        )
        .await;
    }
    asked(
        &state,
        &dsp,
        "run-1-00",
        "Asked again",
        at + minute / 4,
        minute,
    )
    .await;
    assert_eq!(
        went(&state, &dsp, &["run-1-00", "never"]).await,
        [Outcome::Waiting]
    );

    handing(&state, &dsp, at + minute / 4).await.unwrap();
    let waiting = support::sent(&state, &dsp).await;
    assert_eq!(waiting.len(), PARTS);
    assert!(waiting.iter().all(|(number, body, by)| {
        number == DRIVER && body == "You're on tomorrow at 9:40" && by.is_empty()
    }));
    let last = format!("run-1-{PARTS:02}");
    assert_eq!(
        went(&state, &dsp, &["run-1-00", &last]).await,
        [Outcome::Sending, Outcome::Waiting]
    );

    // The next pass hands what the first left, but the one whose time passed meanwhile.
    handing(&state, &dsp, at + minute).await.unwrap();
    assert_eq!(support::sent(&state, &dsp).await.len(), PARTS + 1);
    let late = format!("run-1-{:02}", PARTS + 1);
    assert_eq!(
        went(&state, &dsp, &[&last, &late]).await,
        [Outcome::Sending, Outcome::Failed("too_late".into())]
    );

    // How each went is as its phone says.
    let first = text(&state, &dsp, "run-1-00").await;
    support::reported(&state, &dsp, &first, Status::Delivered).await;
    let second = text(&state, &dsp, "run-1-01").await;
    support::reported(&state, &dsp, &second, Status::Failed).await;
    assert_eq!(
        went(&state, &dsp, &["run-1-00", "run-1-01"]).await,
        [Outcome::Delivered, Outcome::Failed("No service".into())]
    );

    // With its phone unseen for minutes, so offline, nothing is handed, and what waits past its time fails as that.
    let offline = at + 10 * minute;
    asked(
        &state,
        &dsp,
        "run-2-00",
        "You're on tomorrow",
        offline,
        minute,
    )
    .await;
    handing(&state, &dsp, offline).await.unwrap();
    assert_eq!(went(&state, &dsp, &["run-2-00"]).await, [Outcome::Waiting]);
    handing(&state, &dsp, offline + minute + 1).await.unwrap();
    assert_eq!(
        went(&state, &dsp, &["run-2-00"]).await,
        [Outcome::Failed("phones_offline".into())]
    );

    // One asked from a phone removed since fails at once, though its time hasn't come.
    let removed = offline + 2 * minute;
    asked(
        &state,
        &dsp,
        "run-3-00",
        "You're on tomorrow",
        removed,
        minute,
    )
    .await;
    let at_dsp = dsp.clone();
    state
        .run(move |db| {
            let phone = support::paired_phone(db, &at_dsp)?;
            assert_eq!(
                unready(db, &at_dsp, &phone, removed)?,
                Some(Unready::PhoneOffline)
            );
            db.phones_remove(&at_dsp, None, &phone, removed)?;
            assert_eq!(
                unready(db, &at_dsp, &phone, removed)?,
                Some(Unready::NoPhone)
            );
            assert_eq!(phones(db, &at_dsp, removed)?, []);
            Ok(())
        })
        .await
        .unwrap();
    handing(&state, &dsp, removed).await.unwrap();
    assert_eq!(
        went(&state, &dsp, &["run-3-00"]).await,
        [Outcome::Failed("phones_removed".into())]
    );

    // Tried again by a member, one that failed goes from the phone it named or not at all,
    // though the DSP has paired another since.
    let (at_dsp, failed) = (dsp.clone(), second);
    state
        .run(move |db| {
            let code = dispatch_core::foundation::crypto::sha("second-phone");
            let owner = dispatch_core::testing::a_user(db);
            db.phones_new_pairing(&at_dsp, None, &owner, &code, removed)?;
            let pairing = crate::backend::phone::storage::Pairing {
                number: "+12065550101",
                model: "Pixel 8a",
                app_version: "1.0.0",
            };
            db.phones_pair(&at_dsp, &code, "second-key", &pairing, removed)?;
            let error = outbox::retry(db, &at_dsp, &failed, removed).unwrap_err();
            assert_eq!(error.code.as_str(), "phones_none");
            // Another automation's same key is another text, which this one's never reads.
            let other = outcomes(db, &at_dsp, "roll-call", &["run-1-00".to_owned()])?;
            assert_eq!(other, []);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_automations_text_is_filed_under_its_name_and_answers_nothing_that_waits() {
    let (_root, state, dsp) = started();
    let at = now();
    let question = support::texted(&state, &dsp, DRIVER, "Am I on tomorrow?", at - 5_000);
    let question = question.await;
    asked(
        &state,
        &dsp,
        "run-1",
        "You're on tomorrow at 9:40",
        at,
        60_000,
    )
    .await;
    handing(&state, &dsp, at).await.unwrap();

    let reminder = text(&state, &dsp, "run-1").await;
    let conversation = filed(&state, &dsp, &reminder).await;
    assert_eq!(conversation.id, filed(&state, &dsp, &question).await.id);
    let (shared, at_dsp) = (state.clone(), dsp.clone());
    let (shown, message) = state
        .read(move |db| {
            Ok((
                reading::one(db, &shared, &at_dsp, None, &conversation.id)?,
                reading::message(db, &shared, &at_dsp, None, &reminder)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        (shown.state, shown.waiting_since),
        (ConversationState::Waiting, Some(at - 5_000))
    );
    let sender = message.sender.unwrap();
    assert_eq!(
        (sender.automation_id.as_deref(), sender.name.as_str()),
        (Some("shift-reminder"), "Shift reminder")
    );
    assert_eq!((sender.user_id, sender.phone_id), (None, None));
}

#[tokio::test]
async fn a_member_may_text_from_a_phone_only_with_what_its_lines_page_takes() {
    let (_root, state, dsp) = started();
    let owner = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let without = Context {
        owner: false,
        permissions: vec!["phones.manage".into()],
        ..owner.clone()
    };
    let desk = Line {
        id: "front_desk",
        name: "Front Desk",
    };
    let of = dsp.clone();
    let may = state
        .run(move |db| {
            let own = support::paired_phone(db, &of)?;
            // A line whose feature keeps no Message display has no page to text from.
            let desk = support::pair_to(db, &of, desk, "+12065550144");
            Ok([
                may_text(db, &owner, &own)?,
                may_text(db, &without, &own)?,
                may_text(db, &owner, &desk)?,
                may_text(db, &owner, "phone_gone")?,
            ])
        })
        .await
        .unwrap();
    assert_eq!(may, [true, false, false, false]);
}
