//! What the page reads as its conversations change, and the latest message the sidebar
//! shows for each one waiting.
use super::*;
use crate::backend::{
    groups::send,
    slack::{delivery, reply},
    support::{self, USE},
    texts::storage::ContactStore,
};
use std::sync::Arc;

const TEAM: &str = "T0FIXTURE2";

#[tokio::test]
async fn overview_lists_waiting_across_sections_before_answered_in_the_same_section_order() {
    support::install();
    let (_root, db, dsp) = dispatch_core::testing::bootstrapped();
    support::pair_own(&db, &dsp, "+12065550100");
    let state = State::new(db.config.clone()).unwrap();
    let at = 1_700_000_000_000;
    let dm = support::written("1700000000.000000", at, "Back at the station");
    let done = db.keep_communications_message(&dsp, &dm).unwrap().unwrap();
    db.mark_communications_done(&dsp, &done.conversation, "me", None)
        .unwrap();
    let mut other = support::written("1700000001.000000", at + 1000, "Which bay?");
    other.user = "U0CASEY".into();
    other.channel = "D0CASEY".into();
    let waiting = db
        .keep_communications_message(&dsp, &other)
        .unwrap()
        .unwrap();
    let text = support::texted(&state, &dsp, "+14255550198", "On my way", at + 2000).await;
    let answered = support::filed(&state, &dsp, &text).await;
    db.mark_communications_text_done(&dsp, &answered.id, "me", None)
        .unwrap();
    let text = support::texted(&state, &dsp, "+14255550199", "Need a van", at).await;
    let number = support::filed(&state, &dsp, &text).await;

    let page = overview(&db, &state, &dsp, None, "me", None).unwrap();
    let ids: Vec<_> = page.conversations.into_iter().map(|each| each.id).collect();
    assert_eq!(page.waiting, 2);
    assert_eq!(
        ids,
        [
            waiting.conversation,
            number.id,
            done.conversation,
            answered.id
        ]
    );
}

#[tokio::test]
async fn a_slack_update_counts_a_waiting_text_even_when_its_contact_cannot_be_read() {
    support::install();
    let (_root, db, dsp) = dispatch_core::testing::bootstrapped();
    let phone = support::pair_own(&db, &dsp, "+12065550100");
    let state = State::new(db.config.clone()).unwrap();
    let number = "+14255550199";
    support::texted(&state, &dsp, number, "At the gate", 1_700_000_000_000).await;
    let before = db.communications_revision(&dsp, None).unwrap();
    db.save_communications_contact(&dsp, number, "Yard", "me")
        .unwrap();
    let saved = db.communications_revision(&dsp, None).unwrap();
    let dm = support::written("1700000001.000000", 1_700_000_001_000, "Running late");
    let kept = db.keep_communications_message(&dsp, &dm).unwrap().unwrap();

    // A page behind on both changes needs the name it missed.
    let (both, _) = updates(&db, &state, &dsp, None, before, "me").unwrap();
    assert_eq!(both.conversations.len(), 2);
    assert!(
        both.conversations
            .iter()
            .any(|each| each.with.name == "Yard")
    );

    // A page that already saw the contact still gets the DM and the line's phone.
    db.dsp(&dsp)
        .unwrap()
        .exec(
            "UPDATE communications_contacts SET name=x'FF' WHERE number=?",
            [number],
        )
        .unwrap();
    let (slack, _) = updates(&db, &state, &dsp, None, saved, "me").unwrap();
    assert_eq!(slack.waiting, 2);
    assert_eq!(slack.conversations.len(), 1);
    assert_eq!(slack.conversations[0].id, kept.conversation);
    assert_eq!(slack.phones[0].id, phone);
}

/// Each waiting conversation's latest message from whom it's with, by who wrote it and its text.
async fn latest(state: &Arc<State>, dsp: &str) -> Vec<(String, String)> {
    let (shared, dsp) = (state.clone(), dsp.to_owned());
    state
        .read(move |db| waiting(db, &shared, &dsp, None))
        .await
        .unwrap()
        .latest
        .into_iter()
        .map(|each| (each.from, each.message.text))
        .collect()
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn waiting_names_the_latest_message_each_waits_on_from_whom_its_with() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = bot.dsp.clone();
    let c = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    let casey = |text: &str| vec![("Casey Rivera".to_owned(), text.to_owned())];
    support::writes(&state, &dsp, TEAM, "U0FIXCASEY", "Where do I park?").await;
    assert_eq!(latest(&state, &dsp).await, casey("Where do I park?"));

    // A message to a group answers no one: Casey's question is still the latest they wrote.
    let people = [(TEAM.to_owned(), "U0FIXCASEY".to_owned())];
    send::create(
        &state,
        &c,
        USE,
        "Drivers",
        &people,
        "Pick up your vests",
        &[],
    )
    .await
    .unwrap();
    delivery::drain(&state, &dsp).await;
    assert_eq!(latest(&state, &dsp).await, casey("Where do I park?"));

    // Written again, the new message; answered, nothing waits.
    support::writes(&state, &dsp, TEAM, "U0FIXCASEY", "Hello?").await;
    assert_eq!(latest(&state, &dsp).await, casey("Hello?"));
    let conversation = support::conversation_with(&state, &dsp, TEAM, "U0FIXCASEY")
        .await
        .unwrap();
    reply::send(
        &state,
        &c,
        USE,
        &conversation.id,
        "By the door",
        (&[], None),
    )
    .await
    .unwrap();
    assert!(latest(&state, &dsp).await.is_empty());
}
