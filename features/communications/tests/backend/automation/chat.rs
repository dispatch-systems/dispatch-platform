//! Drive the public automation contract and the same Slack sender used by maintenance.
use super::*;
use crate::backend::{
    model::ConversationState,
    slack::delivery::{self, Work},
    support,
};
use dispatch_communications_contract::{Request, for_dsp};
use dispatch_core::Changes;
use dispatch_slack::testing as slack;
use serde_json::json;

const TEAM: &str = "T0FIXTURE2";
const USER: &str = "U0FIXCASEY";

fn request() -> ChatAsked<'static> {
    ChatAsked {
        automation: "shift-reminder",
        key: "tomorrow",
        name: "Shift reminder",
        team: TEAM,
        user: USER,
        body: "Casey, tomorrow at 9:40",
        until: now() + 60_000,
    }
}

#[tokio::test]
async fn a_personalized_dm_goes_once_as_the_automation_and_leaves_the_question_waiting() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = &bot.dsp;
    support::writes(&state, dsp, TEAM, USER, "Which van?").await;
    let before = support::conversation_with(&state, dsp, TEAM, USER)
        .await
        .unwrap();
    let at = dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            let sender = for_dsp(db, &at)?.unwrap();
            let workspaces = sender.workspaces(db, &at)?;
            let members = &workspaces.iter().find(|w| w.id == TEAM).unwrap().members;
            assert!(
                members
                    .iter()
                    .any(|m| m.id == USER && m.name == "Casey Rivera")
            );
            assert!(!members.iter().any(|m| m.id == "U0FIXGONE"));
            let text = request();
            sender.ask(db, &at, Request::Slack(text))?;
            sender.ask(
                db,
                &at,
                Request::Slack(ChatAsked {
                    user: "U0FIXCAM",
                    body: "Asked again",
                    ..text
                }),
            )?;
            assert_eq!(
                sender.outcomes(db, &at, text.automation, &[text.key.into()])?,
                [(text.key.into(), Outcome::Waiting)]
            );
            Ok(())
        })
        .await
        .unwrap();
    delivery::drain(&state, dsp).await;
    let posts = slack::posted(TEAM, "D0FIXCASEY");
    let posts: Vec<_> = posts.iter().filter(|p| p.text == request().body).collect();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].username.as_deref(), Some(request().name));
    assert!(posts[0].icon_url.is_none());
    let after = support::conversation_with(&state, dsp, TEAM, USER)
        .await
        .unwrap();
    assert_eq!(after.state, ConversationState::Waiting);
    assert_eq!(after.waiting_since, before.waiting_since);
    let messages = support::messages(&state, dsp, &after.id).await;
    let sent = messages.iter().find(|m| m.text == request().body).unwrap();
    let by = sent.sender.as_ref().unwrap();
    assert_eq!(by.automation_id.as_deref(), Some(request().automation));
    assert_eq!(by.name, request().name);
    assert!(by.user_id.is_none() && sent.group.is_none());
    let at = dsp.clone();
    state
        .read(move |db| {
            let sender = for_dsp(db, &at)?.unwrap();
            let keys = ["unknown".into(), request().key.into()];
            assert!(sender.outcomes(db, &at, "other", &keys)?.is_empty());
            assert_eq!(
                sender.outcomes(db, &at, request().automation, &keys)?,
                [(request().key.into(), Outcome::Sent)]
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn after_expiry_only_a_post_already_in_slack_is_kept() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = &bot.dsp;
    let at = dsp.clone();
    let id = state
        .write(Changes::Everything, move |db| {
            let text = ChatAsked {
                user: "U0FIXCAM",
                body: "Cam, tomorrow at 10:15",
                ..request()
            };
            ask(db, &at, &text)?;
            let item = due(db, &at, TEAM, now())?.unwrap();
            claim(db, &at, &item.message, now(), now() - 1)?;
            ask(
                db,
                &at,
                &ChatAsked {
                    key: "late",
                    body: "Expired shift",
                    ..text
                },
            )?;
            db.dsp(&at)?
                .exec("UPDATE communications_automated_chat SET until=0", [])?;
            Ok(item.message)
        })
        .await
        .unwrap();
    let posted = bot.call("chat.postMessage", &json!({
        "channel": "D0FIXCAM", "text": "Cam, tomorrow at 10:15",
        "metadata": {"event_type": "dispatch_automated_message", "event_payload": {"message": id}}
    })).await.unwrap();
    delivery::drain(&state, dsp).await;
    let conversation = support::conversation_with(&state, dsp, TEAM, "U0FIXCAM")
        .await
        .unwrap();
    let kept = support::messages(&state, dsp, &conversation.id).await;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].ts, posted["ts"].as_str().unwrap());
    let at = dsp.clone();
    state
        .read(move |db| {
            assert_eq!(
                outcomes(
                    db,
                    &at,
                    request().automation,
                    &["late".into(), request().key.into()]
                )?,
                [
                    (
                        "late".into(),
                        Outcome::Failed("communications_expired".into())
                    ),
                    (request().key.into(), Outcome::Sent)
                ]
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn switching_off_the_chosen_workspace_stops_a_queued_dm_even_with_another_account() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = &bot.dsp;
    support::workspace(&state, dsp, "T0FIXTURE1").await;
    let at = dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            ask(
                db,
                &at,
                &ChatAsked {
                    user: "U0FIXJORDAN",
                    ..request()
                },
            )
        })
        .await
        .unwrap();
    slack::switch(&state, dsp, TEAM, messages::ID, false).await;
    delivery::drain(&state, dsp).await;
    let at = dsp.clone();
    state
        .read(move |db| {
            let choices = workspaces(db, &at)?;
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].id, "T0FIXTURE1");
            assert_eq!(
                outcomes(db, &at, request().automation, &[request().key.into()])?,
                [(
                    request().key.into(),
                    Outcome::Failed("communications_off".into())
                )]
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_deferred_open_retries_without_another_maintenance_pass() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = &bot.dsp;
    let at = dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            let reminder = ChatAsked {
                until: now() + 40_000,
                ..request()
            };
            ask(db, &at, &reminder)?;
            let item = due(db, &at, TEAM, now())?.unwrap();
            claim(db, &at, &item.message, now(), now() + 60_000)?;
            let Work::Automated(chat) = &item.work else {
                panic!("not an automation's");
            };
            chat.finish(
                db,
                &at,
                &item,
                &Attempt::Later {
                    reason: kit::RATE_LIMITED.as_str().into(),
                    at: now() + 3_000,
                    counted: false,
                    unposted: true,
                },
            )?;
            ask(
                db,
                &at,
                &ChatAsked {
                    key: "ready",
                    user: "U0FIXCAM",
                    body: "Cam, tomorrow at 10:20",
                    ..reminder
                },
            )
        })
        .await
        .unwrap();

    let mut updates = crate::backend::live::listen(&state, dsp, None);
    delivery::drain(&state, dsp).await;
    let status = || {
        let at = dsp.clone();
        state.read(move |db| {
            outcomes(
                db,
                &at,
                request().automation,
                &["ready".into(), request().key.into()],
            )
        })
    };
    let first = status().await.unwrap();
    assert_eq!(first[0].1, Outcome::Sent);
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while status().await.unwrap()[1].1 != Outcome::Sent {
            updates.changed().await.unwrap();
        }
    })
    .await
    .expect("the workspace should wake for the deferred DM before maintenance");
}

#[tokio::test]
async fn a_private_document_is_posted_but_its_link_and_pin_stay_out_of_the_conversation() {
    let (_root, state, bot) = support::connected(TEAM).await;
    let dsp = &bot.dsp;
    let at = dsp.clone();
    const BODY: &str = "Private invitation with code";
    state
        .write(Changes::Everything, move |db| {
            let text = ChatAsked {
                automation: dispatch_communications_contract::PRIVATE_DOCUMENT,
                key: "notice",
                name: "Private document",
                body: BODY,
                ..request()
            };
            ask(db, &at, &text)?;
            assert_eq!(db.dsp(&at)?.count("SELECT count(*) FROM communications_automated_chat WHERE instr(body,?)>0",[BODY])?,0);
            // A pre-document Slack worker must not claim the request.
            assert_eq!(db.dsp(&at)?.count("SELECT count(*) FROM communications_automated_chat WHERE delivered_id IS NULL AND failed IS NULL AND pending_audit IS NULL",[])?,0);
            assert_eq!(outcomes(db,&at,text.automation,&[text.key.into()])?[0].1, Outcome::Waiting);
            Ok(())
        })
        .await
        .unwrap();
    delivery::drain(&state, dsp).await;
    let posts = slack::posted(TEAM, "D0FIXCASEY");
    assert!(posts.iter().any(|p| p.text == BODY));
    let thread = support::conversation_with(&state, dsp, TEAM, USER)
        .await
        .unwrap();
    let messages = support::messages(&state, dsp, &thread.id).await;
    assert!(messages.iter().any(|m| m.text == "Private document"));
    assert!(!messages.iter().any(|m| m.text == BODY));
}
