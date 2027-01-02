//! The texts automations send: each handed to the phone it was asked from once for its key, the earliest asked
//! first and no faster than a phone sends, and failed once no phone took it in time; filed where
//! its number's texts are, under its automation's name, answering nothing that waits there.
use super::*;
use crate::ConversationState;
use crate::backend::automation::pace::parts;
use crate::backend::phone::{
    model::EXPIRY_MS,
    storage::{Line, StatusReport, TextStore},
};
use crate::backend::{
    phone::model::Status,
    support::{self, filed, started},
    texts::reading,
};
use dispatch_communications_contract::PRIVATE_DOCUMENT;
use dispatch_core::{Changes, accounts::Context, db::now};

const DRIVER: &str = "+12535550177";

/// Asks for `body` to go to `DRIVER` for the Shift reminder, by `key`, at `at`, to be handed
/// within `wait` milliseconds.
async fn asked(state: &Arc<State>, dsp: &str, key: &str, body: &str, at: i64, wait: i64) {
    let (dsp, key, body) = (dsp.to_owned(), key.to_owned(), body.to_owned());
    state
        .write(Changes::Everything, move |db| {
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
    // With nothing asked for, a pass takes no write turn.
    support::unwritten(&state, handing(&state, &dsp, at))
        .await
        .unwrap();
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
    assert_eq!(waiting.len(), 1);
    assert!(waiting.iter().all(|(number, body, by)| {
        number == DRIVER && body == "You're on tomorrow at 9:40" && by.is_empty()
    }));
    // How long is left counts the one its phone already has, as well as those behind it.
    let id = dsp.clone();
    let left = state
        .read(move |db| {
            crate::backend::automation::progress::progress(
                db,
                &id,
                "shift-reminder",
                &["run-1-00", "run-1-01"],
            )
        })
        .await
        .unwrap();
    assert_eq!(left["run-1-00"].seconds, 0);
    assert!(left["run-1-01"].seconds > 0);
    let last = format!("run-1-{PARTS:02}");
    assert_eq!(
        went(&state, &dsp, &["run-1-00", &last]).await,
        [Outcome::Sending, Outcome::Waiting]
    );

    // Even after a long disconnect the outbox holds only one. Once it reports
    // success there's no catch-up burst, including on a second pass at the same time.
    let first = text(&state, &dsp, "run-1-00").await;
    handing(&state, &dsp, at + minute / 2 + 100).await.unwrap();
    assert_eq!(support::sent(&state, &dsp).await.len(), 1);
    support::reported(&state, &dsp, &first, Status::Delivered).await;
    handing(&state, &dsp, at + minute / 2 + 100).await.unwrap();
    let second = text(&state, &dsp, "run-1-01").await;
    support::reported(&state, &dsp, &second, Status::Failed).await;
    for index in 2..=PARTS {
        let due = at + minute + 100 + (index as i64 - 2) * GAP;
        handing(&state, &dsp, due - 1).await.unwrap();
        assert!(support::sent(&state, &dsp).await.is_empty());
        handing(&state, &dsp, due).await.unwrap();
        assert_eq!(support::sent(&state, &dsp).await.len(), 1);
        if index < PARTS {
            let id = text(&state, &dsp, &format!("run-1-{index:02}")).await;
            support::reported(&state, &dsp, &id, Status::Sent).await;
        }
    }
    let late = format!("run-1-{:02}", PARTS + 1);
    assert_eq!(
        went(&state, &dsp, &[&last, &late]).await,
        [Outcome::Sending, Outcome::Failed("too_late".into())]
    );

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
        .write(Changes::Everything, move |db| {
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
        .write(Changes::Everything, move |db| {
            support::pair_own(db, &at_dsp, "+12065550101");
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
        .write(Changes::Everything, move |db| {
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

#[tokio::test]
async fn held_messages_wait_for_their_own_receipt_without_blocking_other_texts() {
    use crate::backend::automation::chat;
    use dispatch_communications_contract::ChatAsked;

    let (_root, state, dsp) = started();
    let at = now();
    asked(&state, &dsp, "regular", "Regular reminder", at, 60_000).await;
    let of = dsp.clone();
    state.write(Changes::Everything, move |db| {
        let phone = support::paired_phone(db, &of)?;
        for key in ["confirmed", "abandoned"] {
            let text = Asked {
                key, automation: "test", name: "Test", from: &phone, to: DRIVER, body: key, until: at + 60_000,
            };
            insert(db, &of, &text, at, Some(key))?;
        }
        let chat = ChatAsked {
            key: "chat", automation: "test", name: "Test", team: "T1", user: "U1", body: "Held", until: at + 60_000,
        };
        chat::insert(db, &of, &chat, at, Some("unconfirmed"))?;
        assert!(chat::due(db, &of, "T1", at)?.is_none());
        // A rollback worker knows only the original delivery predicates. It must
        // see the regular reminder and neither held queue, even before recovery.
        let queue = db.dsp(&of)?;
        let legacy_sms = queue.query_as::<(String,)>(
            "SELECT body FROM communications_automated_texts \
             WHERE device=? AND text_id IS NULL AND failed IS NULL",
            [&phone],
        )?;
        let legacy_chat = queue.count(
            "SELECT count(*) FROM communications_automated_chat \
             WHERE delivered_id IS NULL AND failed IS NULL AND due_at<=?1 AND coalesce(claimed_until,0)<=?1",
            [at],
        )?;
        assert_eq!((legacy_sms, legacy_chat), (vec![("Regular reminder".into(),)], 0));
        db.platform.exec(
            "INSERT INTO communications_audit_receipts(dsp_id, receipt) VALUES (?, 'confirmed')", [&of],
        )?;
        db.platform.exec("CREATE TRIGGER interrupt_release BEFORE DELETE ON communications_audit_receipts \
            BEGIN SELECT RAISE(ABORT, 'release unavailable'); END", [])?;
        Ok(())
    }).await.unwrap();

    // Even if recovery is unavailable, the normal run can proceed on the same phone.
    assert!(handing(&state, &dsp, at).await.is_err());
    let first = support::sent(&state, &dsp).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "Regular reminder");

    state
        .write(Changes::Everything, |db| {
            db.platform.exec("DROP TRIGGER interrupt_release", [])?;
            Ok(())
        })
        .await
        .unwrap();
    handing(&state, &dsp, at).await.unwrap();
    assert_eq!(support::sent(&state, &dsp).await.len(), 1);
    support::reported(
        &state,
        &dsp,
        &text(&state, &dsp, "regular").await,
        Status::Sent,
    )
    .await;
    handing(&state, &dsp, now() + GAP).await.unwrap();
    let sent = support::sent(&state, &dsp).await;
    assert_eq!(sent.len(), 1);
    assert!(sent.iter().any(|(_, body, _)| body == "confirmed"));
    state
        .read(move |db| {
            assert!(!audited::pending(db, &dsp)?);
            assert!(chat::due(db, &dsp, "T1", at)?.is_none());
            Ok(())
        })
        .await
        .unwrap();
}

#[test]
fn large_queues_share_a_rolling_part_budget_without_bursts() {
    assert_eq!(parts(&"^".repeat(81)), 2);
    assert_eq!(parts(&"🌤".repeat(36)), 2);
    for count in [80, 200, 500] {
        for cost in [1, 2, 3] {
            let mut pace = Pace::default();
            let mut handed = Vec::new();
            for index in 0..count {
                let slot = pace.slot(0, cost);
                if index > 0 {
                    assert!(slot - handed[index - 1] >= GAP);
                }
                handed.push(slot);
                assert!(
                    handed.iter().filter(|time| **time > slot - 60_000).count() * cost <= PARTS
                );
            }
            let per_minute = PARTS / cost;
            let last = count - 1;
            assert_eq!(
                handed[last],
                (last / per_minute) as i64 * 60_000 + (last % per_minute) as i64 * GAP
            );
        }
    }
}

#[tokio::test]
async fn oversized_texts_do_not_cost_the_next_text_its_slot() {
    let (_root, state, dsp) = started();
    let start = now() + 1_000;
    asked(&state, &dsp, "oversize", &"😀".repeat(510), start, 600_000).await;
    asked(
        &state,
        &dsp,
        "oversize-2",
        &"😀".repeat(510),
        start,
        600_000,
    )
    .await;
    asked(&state, &dsp, "ready", "Reminder", start, GAP).await;
    handing(&state, &dsp, start).await.unwrap();
    assert_eq!(
        went(&state, &dsp, &["oversize", "oversize-2", "ready"]).await,
        [
            Outcome::Failed("sms_too_long".into()),
            Outcome::Failed("sms_too_long".into()),
            Outcome::Sending
        ]
    );
}

#[tokio::test]
async fn a_failure_pause_survives_the_first_failure_aging_out() {
    let (_root, state, dsp) = started();
    let start = now() + 1_000;
    for (index, seconds) in [0, 60, 120].into_iter().enumerate() {
        let at = start + seconds * 1_000;
        let key = format!("failed-{index}");
        let of = dsp.clone();
        state
            .write(Changes::Everything, move |db| {
                db.phones_seen(&of, &support::paired_phone(db, &of)?, at)
            })
            .await
            .unwrap();
        asked(&state, &dsp, &key, "Reminder", at, 600_000).await;
        handing(&state, &dsp, at).await.unwrap();
        support::reported(
            &state,
            &dsp,
            &text(&state, &dsp, &key).await,
            Status::Failed,
        )
        .await;
    }
    asked(
        &state,
        &dsp,
        "next",
        "Next reminder",
        start + 121_000,
        600_000,
    )
    .await;
    handing(&state, &dsp, start + 239_999).await.unwrap();
    assert_eq!(went(&state, &dsp, &["next"]).await, [Outcome::Waiting]);
    handing(&state, &dsp, start + 240_000).await.unwrap();
    assert_eq!(went(&state, &dsp, &["next"]).await, [Outcome::Sending]);
}

#[tokio::test]
async fn document_phones_recheck_visibility_even_for_a_previously_authorized_member() {
    use dispatch_core::tenancy::visibility::Visibility;
    let (_root, state, dsp) = started();
    let owner = support::member(&state, &dsp, "Test", "Owner", "owner@example.test").await;
    state
        .write(Changes::Everything, move |db| {
            let phone = support::paired_phone(db, &dsp)?;
            assert_eq!(shown_phones(db, &owner)?[0].id, phone);
            for visibility in [Visibility::Hidden, Visibility::Beta] {
                db.set_visibility(&dsp, "communications", visibility, &owner.acting.id)?;
                assert!(shown_phones(db, &owner)?.is_empty());
            }
            db.set_visibility(&dsp, "communications", Visibility::Shown, &owner.acting.id)?;
            let denied = Context {
                owner: false,
                permissions: Vec::new(),
                ..owner
            };
            assert!(shown_phones(db, &denied)?.is_empty());
            Ok(())
        })
        .await
        .unwrap();
}

async fn hand_private(state: &Arc<State>, dsp: &str) {
    let at = now();
    let of = dsp.to_owned();
    state
        .write(Changes::Everything, move |db| {
            let phone = support::paired_phone(db, &of)?;
            ask(
                db,
                &of,
                &Asked {
                    key: "notice",
                    automation: PRIVATE_DOCUMENT,
                    name: "Document",
                    from: &phone,
                    to: DRIVER,
                    body: "Private invitation with code",
                    until: at + 60_000,
                },
                at,
            )?;
            assert_eq!(db.dsp(&of)?.count("SELECT count(*) FROM communications_automated_texts WHERE instr(body,'Private invitation with code')>0",[])?,0);
            // Only a worker that understands private deliveries may pick it up.
            assert_eq!(db.dsp(&of)?.count("SELECT count(*) FROM communications_automated_texts WHERE text_id IS NULL AND failed IS NULL AND pending_audit IS NULL",[])?,0);
            assert_eq!(outcomes(db,&of,PRIVATE_DOCUMENT,&["notice".into()])?[0].1, Outcome::Waiting);
            Ok(())
        })
        .await
        .unwrap();
    handing(state, dsp, at + 1000).await.unwrap();
    assert_eq!(
        support::sent(state, dsp).await[0].1,
        "Private invitation with code"
    );
}

#[tokio::test]
async fn private_delivery_reaches_the_device_but_not_the_conversation_or_manual_retry() {
    let (_root, state, dsp) = started();
    hand_private(&state, &dsp).await;
    let notice = text(&state, &dsp, "notice").await;
    let (shared, of) = (state.clone(), dsp.clone());
    let message = state
        .read(move |db| reading::message(db, &shared, &of, None, &notice))
        .await
        .unwrap();
    assert_eq!(message.text, "Private document");
    assert_eq!(
        message.status,
        Some(crate::backend::texts::model::TextStatus::Waiting)
    );
    state
        .write(Changes::Everything, move |db| {
            let (id, body) = db
                .dsp(&dsp)?
                .one_as::<(String, String)>(
                    "SELECT id,body FROM phones_texts WHERE automation=?",
                    [PRIVATE_DOCUMENT],
                )?
                .unwrap();
            assert_eq!(body, "Private document");
            // The previous phone outbox must never send the placeholder.
            assert_eq!(db.dsp(&dsp)?.count("SELECT count(*) FROM phones_texts WHERE origin='dispatch' AND status='waiting'",[])?,0);
            assert_eq!(outcomes(db,&dsp,PRIVATE_DOCUMENT,&["notice".into()])?[0].1, Outcome::Sending);
            let phone = support::paired_phone(db,&dsp)?;
            let (sent,attempt) = db.phones_outbox(&dsp,&phone)?.pop().unwrap();
            assert_eq!(sent.status,Some(Status::Waiting));
            assert!(db.phones_status(&dsp,&phone,&StatusReport {
                id:id.clone(), attempt, status:Status::Failed, at:now(), error:Some("No service".into()),
            })?);
            assert!(db.phones_retry(&dsp, &id, now()).is_err());
            assert!(db.dsp(&dsp)?.exec("UPDATE phones_texts SET status='waiting' WHERE id=?", [&id]).is_err());
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_online_phone_can_move_on_after_a_private_result_was_lost_during_rollback() {
    let (_root, state, dsp) = started();
    hand_private(&state, &dsp).await;
    let of = dsp.clone();
    let (phone, id, attempt, expires) = state
        .write(Changes::Everything, move |db| {
            let phone = support::paired_phone(db, &of)?;
            let (text, attempt) = db.phones_outbox(&of, &phone)?.pop().unwrap();
            // The paper-only release acknowledges a failure without advancing
            // this attempt. Relay discards that report and stays connected.
            let expires = text.at + EXPIRY_MS;
            db.phones_seen(&of, &phone, expires - 1)?;
            Ok((phone, text.id, attempt, expires))
        })
        .await
        .unwrap();

    asked(&state, &dsp, "next", "Your shift", expires - 1, 60_000).await;
    filing::expire(&state, &dsp, expires - 1).await.unwrap();
    handing(&state, &dsp, expires - 1).await.unwrap();
    assert_eq!(went(&state, &dsp, &["next"]).await, [Outcome::Waiting]);
    filing::expire(&state, &dsp, expires).await.unwrap();
    handing(&state, &dsp, expires).await.unwrap();
    assert_eq!(went(&state, &dsp, &["next"]).await, [Outcome::Sending]);
    let pending = support::sent(&state, &dsp).await;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].1, "Your shift");

    state
        .write(Changes::Everything, move |db| {
            let result = || outcomes(db, &dsp, PRIVATE_DOCUMENT, &["notice".into()]);
            assert_eq!(result()?[0].1, Outcome::Failed("phones_unconfirmed".into()));
            // A late success for the original attempt is still authoritative.
            assert!(db.phones_status(
                &dsp,
                &phone,
                &StatusReport {
                    id,
                    attempt,
                    status: Status::Sent,
                    at: expires + 1,
                    error: None,
                }
            )?);
            assert_eq!(result()?[0].1, Outcome::Sent);
            Ok(())
        })
        .await
        .unwrap();
}
