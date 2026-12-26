//! Messaging a group: each person gets it once, in their own direct message, under the sender's
//! name; their answers are the group's until the DSP writes to them alone, and their
//! conversations are listed under it while nothing they wait on is older; sending picks up after
//! a restart without a second copy, and waits while the DSP is disabled; one that can't go isn't
//! sent; one waits while its workspace needs reconnecting; none goes out over two hours late, and
//! each person's panel says why it wasn't sent; the groups to choose from hold someone each; and
//! what a message to a group may carry is offered with them, as Slack's.
use super::*;
use crate::api::types::ComposeLimits;
use crate::api::types::GroupEntry;
use crate::backend::{
    compose::SLACK,
    inbox,
    model::ConversationState,
    sections,
    slack::{
        delivery, reply,
        storage::{
            conversations::Conversation,
            messages::{MessageStore, Written},
        },
    },
    support::{self, DRIVERS, USE},
};
use crate::integrations::messages::ID;
use dispatch_core::{
    Changes,
    accounts::Context,
    db::now,
    foundation::clock,
    manifest::people::{Person, PersonRole},
    testing,
};
use dispatch_routes_contract::RouteDay;
use dispatch_slack::{kit, testing as slack};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
use storage::{
    deliveries::{Delivered, DeliveryStore},
    groups::{GroupMessage, GroupStore, Member, Writing},
};

const DRIVERS_TEAM: &str = "T0FIXTURE2";
const OPERATIONS: &str = "T0FIXTURE1";

/// Driver Match's person `code`, named `name`, in the role `role`, holding the Slack accounts
/// `slack` (each a workspace and member ID) and the drivers' IDs `ids`.
fn person(
    code: &str,
    name: &str,
    role: PersonRole,
    slack: &[(&str, &str)],
    ids: &[&str],
) -> Person {
    Person {
        code: code.into(),
        name: name.into(),
        names: vec![name.into()],
        role,
        title: None,
        ids: BTreeMap::from([
            (
                kit::SOURCE,
                slack
                    .iter()
                    .map(|(team, user)| kit::member_id(team, user))
                    .collect(),
            ),
            (DRIVERS, ids.iter().map(|id| (*id).to_owned()).collect()),
        ]),
        emails: Vec::new(),
        phones: Vec::new(),
        added_phones: Vec::new(),
        confirmed: true,
        photo: None,
    }
}
/// A platform owner, whom the DSP knows as Platform support.
async fn owner(state: &Arc<State>, dsp: &str) -> Context {
    support::member(state, dsp, "Test", "Owner", "owner@example.test").await
}
/// The members `people`, each a workspace and a member ID.
fn members(people: &[(&str, &str)]) -> Vec<(String, String)> {
    people
        .iter()
        .map(|(team, user)| ((*team).to_owned(), (*user).to_owned()))
        .collect()
}
/// Makes a group of `people` named `name`, with what `c` wrote, and sends it.
async fn sent(
    state: &Arc<State>,
    c: &Context,
    name: &str,
    people: &[(&str, &str)],
    text: &str,
) -> crate::api::types::Group {
    let group = send::create(state, c, USE, name, &members(people), text, &[])
        .await
        .unwrap();
    delivery::drain(state, &c.dsp.id).await;
    group
}
/// What the bot posted in the workspace's direct message with `user` carrying the group message
/// `message`.
fn posts(team: &str, user: &str, message: &str) -> Vec<slack::Posted> {
    slack::posted(team, &format!("D{}", &user[1..]))
        .into_iter()
        .filter(|post| post.metadata["event_payload"]["message"] == message)
        .collect()
}
/// The group's first message, as kept.
async fn first_message(state: &Arc<State>, dsp: &str, group: &str) -> GroupMessage {
    let (dsp, group) = (dsp.to_owned(), group.to_owned());
    state
        .read(move |db| Ok(db.communications_group_messages(&dsp, &group)?.remove(0)))
        .await
        .unwrap()
}
/// The conversation with the workspace's member `user`, as kept.
async fn with(state: &Arc<State>, dsp: &str, team: &str, user: &str) -> Conversation {
    support::conversation_with(state, dsp, team, user)
        .await
        .unwrap()
}
/// Makes the group message `id` written two hours and a minute earlier than it was.
async fn late(state: &Arc<State>, dsp: &str, id: &str) {
    let (dsp, id) = (dsp.to_owned(), id.to_owned());
    state
        .write(Changes::Everything, move |db| {
            db.dsp(&dsp)?.exec(
                "UPDATE communications_group_messages SET at=at-? WHERE id=?",
                rusqlite::params![2 * 60 * 60 * 1000 + 60_000, id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}
/// Where the group `id` stands with each of its people, and why it wasn't sent them, if it
/// wasn't.
async fn panel(
    state: &Arc<State>,
    dsp: &str,
    id: &str,
) -> Vec<(GroupPersonState, Option<NotSent>)> {
    let (shared, dsp, id) = (state.clone(), dsp.to_owned(), id.to_owned());
    let panel = state
        .read(move |db| people(db, &shared, &dsp, &id))
        .await
        .unwrap();
    panel
        .people
        .into_iter()
        .map(|person| (person.state, person.not_sent))
        .collect()
}
/// The group `id`, as the list reads it.
async fn listed(state: &Arc<State>, dsp: &str, id: &str) -> crate::api::types::Group {
    let (shared, dsp, id) = (state.clone(), dsp.to_owned(), id.to_owned());
    state
        .read(move |db| one(db, &shared, &dsp, &id))
        .await
        .unwrap()
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_group_message_goes_once_to_each_person_in_their_own_direct_message() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    support::workspace(&state, &dsp, OPERATIONS).await;
    // Jordan is in both workspaces, one person to Driver Match.
    let jordan = person(
        "jordan",
        "Jordan Ellis",
        PersonRole::Driver,
        &[(DRIVERS_TEAM, "U0FIXJORDAN"), (OPERATIONS, "U0FIXJORDAN")],
        &[],
    );
    support::know(&state, &dsp, vec![jordan], Vec::new(), Vec::new());
    let c = owner(&state, &dsp).await;
    let picked = [
        (DRIVERS_TEAM, "U0FIXJORDAN"),
        (OPERATIONS, "U0FIXJORDAN"),
        (DRIVERS_TEAM, "U0FIXCAM"),
    ];
    let group = sent(
        &state,
        &c,
        "9:20 AM wave",
        &picked,
        "Station is 20 minutes behind",
    )
    .await;
    assert_eq!((group.name.as_str(), group.people), ("9:20 AM wave", 2));
    let message = first_message(&state, &dsp, &group.id).await;

    // Each in their own direct message, once, under the sender's name and initials.
    let jordans = posts(DRIVERS_TEAM, "U0FIXJORDAN", &message.id);
    assert_eq!(jordans.len(), 1);
    assert_eq!(jordans[0].text, "Station is 20 minutes behind");
    assert_eq!(jordans[0].username.as_deref(), Some("Platform support"));
    assert!(jordans[0].icon_url.as_deref().unwrap().ends_with("/PS.png"));
    assert!(posts(OPERATIONS, "U0FIXJORDAN", &message.id).is_empty());
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCAM", &message.id).len(), 1);

    // It's in each one's own conversation, marked with its group, and has gone to both.
    let cam = with(&state, &dsp, DRIVERS_TEAM, "U0FIXCAM").await;
    let messages = support::messages(&state, &dsp, &cam.id).await;
    let tagged = messages.last().unwrap().group.as_ref().unwrap();
    assert_eq!(
        (tagged.id.as_str(), tagged.name.as_str()),
        (group.id.as_str(), "9:20 AM wave")
    );
    assert_eq!(cam.group.as_deref(), Some(group.id.as_str()));
    let shown = listed(&state, &dsp, &group.id).await;
    let progress = shown.last.unwrap().progress.unwrap();
    assert_eq!((progress.people, progress.sent, progress.failed), (2, 2, 0));
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn answers_are_the_groups_until_the_dsp_writes_to_them_alone() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    // Casey asked something before the group message, still unanswered.
    support::writes(&state, &dsp, DRIVERS_TEAM, "U0FIXCASEY", "Where do I park?").await;
    let picked = [(DRIVERS_TEAM, "U0FIXJORDAN"), (DRIVERS_TEAM, "U0FIXCASEY")];
    let group = sent(&state, &c, "Drivers", &picked, "Pick up your vests").await;
    // A group message answers no one: Casey still waits, on their own.
    let casey = with(&state, &dsp, DRIVERS_TEAM, "U0FIXCASEY").await;
    assert_eq!(
        (casey.state, casey.group),
        (ConversationState::Waiting, None)
    );
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(jordan.group.as_deref(), Some(group.id.as_str()));
    assert_eq!(
        listed(&state, &dsp, &group.id).await.state,
        ConversationState::Responded
    );

    // Jordan answers: waiting, under the group, which waits; Casey's answer is the group's too.
    support::writes(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN", "ok").await;
    support::writes(&state, &dsp, DRIVERS_TEAM, "U0FIXCASEY", "Got it").await;
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(jordan.state, ConversationState::Waiting);
    assert_eq!(jordan.group.as_deref(), Some(group.id.as_str()));
    let shown = listed(&state, &dsp, &group.id).await;
    assert_eq!(shown.state, ConversationState::Waiting);
    assert_eq!(shown.waiting_since, jordan.waiting_since);
    assert_eq!(shown.last.unwrap().text, "Got it");
    let (shared, at, id) = (state.clone(), dsp.clone(), group.id.clone());
    let read = state
        .read(move |db| {
            Ok((
                opened(db, &shared, &at, &id, None)?,
                people(db, &shared, &at, &id)?,
            ))
        })
        .await
        .unwrap();
    let texts: Vec<_> = read
        .0
        .entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(texts, ["Pick up your vests", "ok", "Got it"]);
    let states: Vec<_> = read.1.people.iter().map(|each| each.state).collect();
    assert_eq!(
        states,
        [GroupPersonState::Replied, GroupPersonState::Replied]
    );
    // Written to again as a group, Jordan's answer still waits under it.
    send::again(&state, &c, USE, &group.id, "Vests are by the door", &[])
        .await
        .unwrap();
    delivery::drain(&state, &dsp).await;
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(jordan.state, ConversationState::Waiting);
    assert_eq!(jordan.group.as_deref(), Some(group.id.as_str()));

    // Answered alone, Jordan's is their own again, and the group waits on no one.
    reply::send(&state, &c, USE, &jordan.id, "Thanks", (&[], None))
        .await
        .unwrap();
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(
        (jordan.state, jordan.group),
        (ConversationState::Responded, None)
    );
    assert_eq!(
        listed(&state, &dsp, &group.id).await.state,
        ConversationState::Responded
    );
    // What they write after that answers no group.
    support::writes(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN", "One more thing").await;
    let shown = listed(&state, &dsp, &group.id).await;
    assert_eq!(shown.last.unwrap().text, "Vests are by the door");

    // A later group message moves them under it; Done on the group marks each waiting under it
    // done.
    reply::send(&state, &c, USE, &jordan.id, "Sure", (&[], None))
        .await
        .unwrap();
    let later = sent(
        &state,
        &c,
        "Jordan Ellis",
        &[(DRIVERS_TEAM, "U0FIXJORDAN")],
        "Van 214",
    )
    .await;
    support::writes(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN", "On it").await;
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(jordan.group.as_deref(), Some(later.id.as_str()));
    let marked = |seen: Option<(i64, String)>| {
        let (shared, at, id) = (state.clone(), dsp.clone(), later.id.clone());
        state.read(move |db| {
            let seen = seen.as_ref().map(|(at, id)| (*at, id.as_str()));
            done(db, &shared, &at, &id, "someone", seen)
        })
    };
    // Done covers only what was shown: shown up to before "On it", Jordan still waits; shown up
    // to it, as the group shows it, they're done.
    let shown = jordan.waiting_since.unwrap() - 1;
    assert_eq!(
        marked(Some((shown, String::new()))).await.unwrap().state,
        ConversationState::Waiting
    );
    let (shared, at, id) = (state.clone(), dsp.clone(), later.id.clone());
    let on_it = state
        .read(move |db| opened(db, &shared, &at, &id, None))
        .await
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(on_it.text, "On it");
    let marked = marked(Some((on_it.at, on_it.id))).await.unwrap();
    assert_eq!(marked.state, ConversationState::Responded);
    let jordan = with(&state, &dsp, DRIVERS_TEAM, "U0FIXJORDAN").await;
    assert_eq!(jordan.state, ConversationState::Done);

    // The list: a conversation listed under a group is the group's row, the rest their own.
    let (shared, at) = (state.clone(), dsp.clone());
    let overview = state
        .read(move |db| inbox::overview(db, &shared, &at, None, "nobody", None))
        .await
        .unwrap();
    let rows: Vec<_> = overview
        .conversations
        .iter()
        .map(|each| (each.with.name.as_str(), each.group_id.is_some()))
        .collect();
    assert!(rows.contains(&("Casey Rivera", false)));
    assert!(!rows.iter().any(|(name, _)| *name == "Jordan Ellis"));
    let groups: Vec<_> = overview
        .groups
        .iter()
        .map(|each| each.id.as_str())
        .collect();
    assert_eq!(groups, [later.id.as_str(), group.id.as_str()]);
}

#[tokio::test]
async fn a_group_summary_keeps_a_tied_send_and_checks_its_photo_even_off_the_page() {
    support::install();
    let (_root, store, dsp) = testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let db = store.dsp(&dsp).unwrap();
    let read = || {
        let _held = state.transition.read().unwrap();
        latest(&store, &state, &dsp, "g")
    };
    // The two tables can hold the same ID. With even the Slack place tied, the
    // send wins the summary although the answer comes last on the page.
    db.0.execute_batch(
        "INSERT INTO communications_groups(id,name,created_by,created_at,last_at)
         VALUES ('g','Drivers','owner',1,1);
         INSERT INTO communications_group_messages(id,group_id,text,sent_by,sender_name,at)
         VALUES ('same','g','Send','owner','Owner',1);
         INSERT INTO communications_conversations(id,team_id,user_id,channel_id,name)
         VALUES ('c','T1','U1','D1','Driver');
         INSERT INTO communications_messages(id,conversation_id,ts,direction,text,at,group_id)
         VALUES ('same','c','','in','Answer',1,'g');",
    )
    .unwrap();
    let page = read().unwrap();
    assert_eq!(page.entries.last().unwrap().text, "Answer");
    assert_eq!(page.group.last.unwrap().text, "Send");

    // Even the extra row read for pagination is now an answer. Only the
    // independent summary can encounter the send's damaged photo.
    db.0.execute_batch(
        "WITH RECURSIVE replies(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM replies WHERE n<51)
         INSERT INTO communications_messages(id,conversation_id,ts,direction,text,at,group_id)
         SELECT 'reply'||n,'c',n,'in','Later',n+1,'g' FROM replies;",
    )
    .unwrap();
    assert_eq!(read().unwrap().group.last.unwrap().id, "reply51");
    db.exec(
        "INSERT INTO communications_files(id,group_message_id,name,mime,size,status,added_at)
         VALUES ('photo','same','photo.png','image/png',x'ff','kept',1)",
        [],
    )
    .unwrap();
    assert_eq!(read().unwrap_err().code, "invalid_stored_record");
}

#[tokio::test]
async fn a_groups_answers_of_one_millisecond_are_shown_and_marked_done_in_slacks_order() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let by = owner(&state, &dsp).await.acting.id;
    // The send and both answers share a millisecond. Casey answers first by Slack's `ts`,
    // with their random IDs made to say otherwise.
    let at = dsp.clone();
    let group = state
        .write(Changes::Everything, move |db| {
            let people = [
                ("U0FIXCASEY", "Casey Rivera"),
                ("U0FIXJORDAN", "Jordan Ellis"),
            ];
            let members: Vec<Member> = people
                .iter()
                .map(|(user, name)| Member {
                    team: DRIVERS_TEAM.into(),
                    user: (*user).into(),
                    name: (*name).into(),
                })
                .collect();
            let writing = Writing {
                text: "Pick up your vests",
                by: &by,
                name: "Test Owner",
                initials: None,
                photos: &[],
            };
            let group = db.create_communications_group(&at, "Drivers", &members, &writing)?;
            db.dsp(&at)?.exec(
                "UPDATE communications_group_messages SET at=100123 WHERE group_id=?",
                [&group.id],
            )?;
            let deliveries =
                db.due_communications_deliveries(&at, DRIVERS_TEAM, i64::MAX, 0, 10)?;
            let deliver = |due: &delivery::Due| {
                let channel = format!("D{}", &due.user[1..]);
                let delivered = Delivered {
                    channel: &channel,
                    ts: "100.123001",
                    at: 100_123,
                    photos: &[],
                };
                db.deliver_communications_message(&at, due, "Driver", &delivered)
            };
            deliver(&deliveries[0])?;
            let answers = [
                ("U0FIXCASEY", "Casey Rivera", "100.123100", "Copy", "f"),
                ("U0FIXJORDAN", "Jordan Ellis", "100.123900", "On it", "0"),
            ];
            for (user, name, ts, text, id) in answers {
                let written = Written {
                    team: DRIVERS_TEAM.into(),
                    user: user.into(),
                    channel: format!("D{}", &user[1..]),
                    name: name.into(),
                    ts: ts.into(),
                    thread_ts: None,
                    text: text.into(),
                    at: 100_123,
                    edited_at: None,
                    files: Vec::new(),
                };
                db.keep_communications_message(&at, &written)?;
                db.dsp(&at)?.exec(
                    "UPDATE communications_messages SET id=? WHERE ts=? AND direction='in'",
                    rusqlite::params![format!("msg_{}", id.repeat(32)), ts],
                )?;
            }
            // The second answer arrived before we kept its delivery. It still answers the group.
            deliver(&deliveries[1])?;
            Ok(group.id)
        })
        .await
        .unwrap();
    let (shared, at, id) = (state.clone(), dsp.clone(), group.clone());
    let open = state
        .read(move |db| opened(db, &shared, &at, &id, None))
        .await
        .unwrap();
    assert_eq!(open.group.last.unwrap().text, "On it");
    let answers: Vec<GroupEntry> = open
        .entries
        .into_iter()
        .filter(|entry| entry.conversation_id.is_some())
        .collect();
    let marked = |seen: &GroupEntry| {
        let (shared, at, id) = (state.clone(), dsp.clone(), group.clone());
        let seen = (seen.at, seen.id.clone());
        state.read(move |db| done(db, &shared, &at, &id, "someone", Some((seen.0, &seen.1))))
    };
    let waits = |user| {
        let (state, dsp) = (state.clone(), dsp.clone());
        async move { with(&state, &dsp, DRIVERS_TEAM, user).await.state }
    };
    // Inbox updates count each waiting member once, even under the same group.
    let waiting = || {
        let at = dsp.clone();
        state.read(move |db| Ok(sections::waiting(db, &at, None)?.count))
    };

    // Shown in Slack's order; Done as far as Casey's leaves Jordan's waiting, and as far as
    // Jordan's covers both.
    let texts: Vec<_> = answers.iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!(texts, ["Copy", "On it"]);
    assert_eq!(waiting().await.unwrap(), 2);
    marked(&answers[0]).await.unwrap();
    assert_eq!(waits("U0FIXCASEY").await, ConversationState::Done);
    assert_eq!(waits("U0FIXJORDAN").await, ConversationState::Waiting);
    assert_eq!(waiting().await.unwrap(), 1);
    marked(&answers[1]).await.unwrap();
    assert_eq!(waits("U0FIXJORDAN").await, ConversationState::Done);
    assert_eq!(waiting().await.unwrap(), 0);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn sending_picks_up_after_a_restart_without_a_second_copy() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM"), (DRIVERS_TEAM, "U0FIXCASEY")]);
    let group = send::create(&state, &c, USE, "Wave", &picked, "Running late", &[])
        .await
        .unwrap();
    let message = first_message(&state, &dsp, &group.id).await;
    // Before the server stopped, a try posted to Cam and kept nothing, and one to Casey was
    // claimed and posted nothing; both claims have since run out.
    let at = dsp.clone();
    let due = state
        .read(move |db| db.due_communications_deliveries(&at, DRIVERS_TEAM, now(), 0, 10))
        .await
        .unwrap();
    for item in &due {
        let (at, item) = (dsp.clone(), item.clone());
        state
            .write(Changes::Everything, move |db| {
                db.claim_communications_delivery(&at, &item, now(), now() - 1)
                    .map(drop)
            })
            .await
            .unwrap();
    }
    let posted = bot
        .call(
            "chat.postMessage",
            &json!({"channel": "D0FIXCAM", "text": "Running late", "metadata":
                {"event_type": "dispatch_group_message", "event_payload": {"message": message.id}}}),
        )
        .await
        .unwrap();
    delivery::drain(&state, &dsp).await;
    // Cam has the one post, kept; Casey gets theirs.
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCAM", &message.id).len(), 1);
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCASEY", &message.id).len(), 1);
    let cam = with(&state, &dsp, DRIVERS_TEAM, "U0FIXCAM").await;
    let kept = support::messages(&state, &dsp, &cam.id).await;
    assert_eq!(kept.last().unwrap().ts, posted["ts"].as_str().unwrap());
    let progress = listed(&state, &dsp, &group.id)
        .await
        .last
        .unwrap()
        .progress
        .unwrap();
    assert_eq!((progress.sent, progress.failed), (2, 0));
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_message_waiting_its_turn_waits_while_the_dsp_is_disabled() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM"), (DRIVERS_TEAM, "U0FIXCASEY")]);
    let group = send::create(&state, &c, USE, "Wave", &picked, "Running late", &[])
        .await
        .unwrap();
    let message = first_message(&state, &dsp, &group.id).await;
    let status = |status: &'static str| {
        let (shared, at) = (state.clone(), dsp.clone());
        async move {
            shared
                .write(Changes::Everything, move |db| {
                    testing::set_dsp_status(db, &at, status)
                })
                .await
                .unwrap()
        }
    };
    let progress = || async {
        let progress = listed(&state, &dsp, &group.id).await.last.unwrap().progress;
        progress.map(|p| (p.sent, p.failed))
    };
    // Cam's goes at once; Casey's waits its turn in the workspace, two seconds, and the DSP is
    // disabled meanwhile: it isn't sent, nor given up.
    let sending = tokio::spawn({
        let (state, dsp) = (state.clone(), dsp.clone());
        async move { delivery::drain(&state, &dsp).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    status("suspended").await;
    sending.await.unwrap();
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCAM", &message.id).len(), 1);
    assert!(posts(DRIVERS_TEAM, "U0FIXCASEY", &message.id).is_empty());
    assert_eq!(progress().await, Some((1, 0)));
    // Enabled again, it goes.
    status("active").await;
    delivery::drain(&state, &dsp).await;
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCASEY", &message.id).len(), 1);
    assert_eq!(progress().await, Some((2, 0)));
}

#[tokio::test]
async fn one_that_cant_go_is_not_sent() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    // Someone no longer in the workspace can't be picked.
    let gone = members(&[(DRIVERS_TEAM, "U0FIXJESSE")]);
    let refused = send::create(&state, &c, USE, "Gone", &gone, "Hello", &[])
        .await
        .unwrap_err();
    assert_eq!(refused.code, "communications_contact_not_found");
    // Switched off in the workspace before it went: not sent.
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM")]);
    let group = send::create(&state, &c, USE, "Cam", &picked, "Hello", &[])
        .await
        .unwrap();
    slack::switch(&state, &dsp, DRIVERS_TEAM, ID, false).await;
    delivery::drain(&state, &dsp).await;
    let progress = listed(&state, &dsp, &group.id)
        .await
        .last
        .unwrap()
        .progress
        .unwrap();
    assert_eq!((progress.people, progress.sent, progress.failed), (1, 0, 1));
    let (shared, at, id) = (state.clone(), dsp.clone(), group.id.clone());
    let panel = state
        .read(move |db| people(db, &shared, &at, &id))
        .await
        .unwrap();
    assert_eq!(panel.people[0].state, GroupPersonState::NotSent);
    assert_eq!(panel.people[0].not_sent, Some(NotSent::Off));
    assert_eq!(panel.sent_by, "Platform support");
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_group_message_not_sent_within_two_hours_is_given_up_as_too_late() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM")]);
    let group = send::create(&state, &c, USE, "Wave", &picked, "Running late", &[])
        .await
        .unwrap();
    let message = first_message(&state, &dsp, &group.id).await;
    // Nothing sent it within two hours, as while Communications was off for the DSP.
    late(&state, &dsp, &message.id).await;
    delivery::drain(&state, &dsp).await;
    assert!(posts(DRIVERS_TEAM, "U0FIXCAM", &message.id).is_empty());
    assert_eq!(
        panel(&state, &dsp, &group.id).await,
        [(GroupPersonState::NotSent, Some(NotSent::TooLate))]
    );
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn past_two_hours_a_try_that_may_have_posted_is_looked_for_and_nothing_is_posted_anew() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM"), (DRIVERS_TEAM, "U0FIXCASEY")]);
    let group = send::create(&state, &c, USE, "Wave", &picked, "Running late", &[])
        .await
        .unwrap();
    let message = first_message(&state, &dsp, &group.id).await;
    // Before the server stopped, a try posted to Cam and kept nothing, and one to Casey was
    // claimed and stopped before posting; it's back past the two hours.
    let at = dsp.clone();
    let due = state
        .read(move |db| db.due_communications_deliveries(&at, DRIVERS_TEAM, now(), 0, 10))
        .await
        .unwrap();
    for item in &due {
        let (at, item) = (dsp.clone(), item.clone());
        state
            .write(Changes::Everything, move |db| {
                db.claim_communications_delivery(&at, &item, now(), now() - 1)
                    .map(drop)
            })
            .await
            .unwrap();
    }
    bot.call(
        "chat.postMessage",
        &json!({"channel": "D0FIXCAM", "text": "Running late", "metadata":
            {"event_type": "dispatch_group_message", "event_payload": {"message": message.id}}}),
    )
    .await
    .unwrap();
    late(&state, &dsp, &message.id).await;
    delivery::drain(&state, &dsp).await;
    assert_eq!(posts(DRIVERS_TEAM, "U0FIXCAM", &message.id).len(), 1);
    assert!(posts(DRIVERS_TEAM, "U0FIXCASEY", &message.id).is_empty());
    assert_eq!(
        panel(&state, &dsp, &group.id).await,
        [
            (GroupPersonState::Sent, None),
            (GroupPersonState::NotSent, Some(NotSent::TooLate))
        ]
    );
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_workspace_needing_reconnecting_holds_its_messages_then_says_why_they_went_unsent() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = members(&[(DRIVERS_TEAM, "U0FIXCAM"), (DRIVERS_TEAM, "U0FIXCASEY")]);
    let group = send::create(&state, &c, USE, "Wave", &picked, "Running late", &[])
        .await
        .unwrap();
    slack::disconnect(&state, &dsp, DRIVERS_TEAM).await;
    delivery::drain(&state, &dsp).await;
    let sending = (GroupPersonState::Sending, None);
    assert_eq!(panel(&state, &dsp, &group.id).await, [sending, sending]);
    // Not back within two hours of being written: given up, with why.
    let message = first_message(&state, &dsp, &group.id).await;
    late(&state, &dsp, &message.id).await;
    delivery::drain(&state, &dsp).await;
    let disconnected = (GroupPersonState::NotSent, Some(NotSent::Disconnected));
    assert_eq!(
        panel(&state, &dsp, &group.id).await,
        [disconnected, disconnected]
    );
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn writing_to_a_group_and_a_group_open_say_what_a_message_may_carry_as_slacks() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let c = owner(&state, &dsp).await;
    let picked = [(DRIVERS_TEAM, "U0FIXJORDAN")];
    let group = sent(&state, &c, "Drivers", &picked, "Pick up your vests").await;
    let (shared, at, id) = (state.clone(), dsp.clone(), group.id.clone());
    let (choices, open) = state
        .read(move |db| {
            let zone = db.find_dsp(&at)?.timezone;
            Ok((
                choices::choices(db, &shared, &at, &zone)?,
                opened(db, &shared, &at, &id, None)?,
            ))
        })
        .await
        .unwrap();
    let carries = |limits: ComposeLimits| (limits.text, limits.photos, limits.largest);
    let slacks = (SLACK.text, SLACK.photos, SLACK.largest);
    assert_eq!(carries(choices.limits), slacks);
    assert_eq!(carries(open.limits), slacks);
}

#[tokio::test]
async fn the_groups_to_choose_from_hold_someone_each() {
    let (_root, state, bot) = support::connected(DRIVERS_TEAM).await;
    let dsp = bot.dsp.clone();
    let at = dsp.clone();
    let zone = state
        .read(move |db| Ok(db.find_dsp(&at)?.timezone))
        .await
        .unwrap();
    let today = clock::today(&clock::zone(&zone).unwrap()).to_string();
    let wave = |hour: i64| 1_792_482_000_000 + hour * 3_600_000;
    let route = |driver: &str, at: i64| RouteDay {
        day: today.clone(),
        driver_id: driver.into(),
        route_code: None,
        status: None,
        progress: None,
        vin: None,
        wave_start_at: Some(at),
        planned_departure_at: None,
        departed_at: None,
        first_delivery_at: None,
        last_delivery_at: None,
        session_end_at: None,
        stops: 0,
        stops_completed: 0,
        delivered: 0,
        not_delivered: 0,
        removed: 0,
        breaks_secs: None,
        overtime_secs: None,
        undelivered: Vec::new(),
    };
    let people = vec![
        person(
            "jordan",
            "Jordan Ellis",
            PersonRole::Driver,
            &[(DRIVERS_TEAM, "U0FIXJORDAN")],
            &["A1"],
        ),
        person(
            "cam",
            "Cameron Hayes",
            PersonRole::Driver,
            &[(DRIVERS_TEAM, "U0FIXCAM")],
            &["A2"],
        ),
        person(
            "casey",
            "Casey Rivera",
            PersonRole::Office,
            &[(DRIVERS_TEAM, "U0FIXCASEY")],
            &[],
        ),
        // On a route today, with no Slack account: not one of them.
        person("sam", "Sam Ortiz", PersonRole::Driver, &[], &["A3"]),
    ];
    let routes = vec![
        route("A2", wave(1)),
        route("A1", wave(0)),
        route("A3", wave(2)),
    ];
    support::know(&state, &dsp, people, routes, Vec::new());
    let read = || {
        let (shared, at) = (state.clone(), dsp.clone());
        state.read(move |db| {
            let zone = db.find_dsp(&at)?.timezone;
            choices::choices(db, &shared, &at, &zone)
        })
    };
    let held = |choices: &[crate::api::types::GroupChoice]| -> Vec<(GroupChoiceKind, Vec<String>)> {
        choices
            .iter()
            .map(|choice| (choice.kind, choice.people.clone()))
            .collect()
    };
    let keys = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();

    // Today: everyone on a route, then each wave in order; by role, none for helpers; one
    // workspace, no workspaces.
    let choices = read().await.unwrap();
    assert_eq!(
        held(&choices.today),
        [
            (GroupChoiceKind::Route, keys(&["cam", "jordan"])),
            (GroupChoiceKind::Wave, keys(&["jordan"])),
            (GroupChoiceKind::Wave, keys(&["cam"])),
        ]
    );
    let waves: Vec<_> = choices.today.iter().map(|choice| choice.wave_at).collect();
    assert_eq!(waves, [None, Some(wave(0)), Some(wave(1))]);
    let roles: Vec<_> = choices.roles.iter().map(|choice| choice.role).collect();
    assert_eq!(roles, [Some(PersonRole::Driver), Some(PersonRole::Office)]);
    assert!(choices.workspaces.is_empty());

    // Two workspaces: everyone, and each workspace's, by name. Routes off: nothing today.
    support::workspace(&state, &dsp, OPERATIONS).await;
    support::switch(&state, &dsp, "driving", false).await;
    let choices = read().await.unwrap();
    assert!(choices.today.is_empty());
    let kinds: Vec<_> = choices
        .workspaces
        .iter()
        .map(|choice| (choice.kind, choice.team_id.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        [
            (GroupChoiceKind::Everyone, None),
            (GroupChoiceKind::Workspace, Some(OPERATIONS)),
            (GroupChoiceKind::Workspace, Some(DRIVERS_TEAM)),
        ]
    );
    let morgan = kit::member_id(OPERATIONS, "U0FIXOWNER");
    assert!(choices.workspaces[1].people.contains(&morgan));
    assert!(!choices.workspaces[2].people.contains(&morgan));
}
