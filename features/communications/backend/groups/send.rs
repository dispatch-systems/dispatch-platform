//! Messaging a group. Someone at the DSP picks whom, and writes: the group is kept with its
//! message, and the message goes to each of its people in the background, in their own direct
//! message with the app (`chat:write`, opened first if need be, `im:write`), under the sender's
//! full name and photo (`chat:write.customize`), as an answer does, its photos uploaded once to
//! each workspace (`files:write`). Each workspace drains independently. The bot spaces actual
//! background posts two seconds apart and shares Slack's Retry-After across calls to a method.
//! Rate-limited attempts are retried uncounted. Other failures retry after one, five and
//! fifteen minutes, then give up. One to a workspace where Slack needs updating or reconnecting waits, uncounted,
//! five minutes at a time. One to a workspace where Communications no longer works, or a member no
//! longer there, isn't sent at all; nor is one not sent within two hours of being written, too late
//! by then, which keeps as why what it last waited on, if it waited on Slack. No try starts a post
//! past then, nor waits on Slack past it to post; one that may have posted before then is still
//! looked for, and kept if it's there.
//!
//! Each message to each person is kept until it's sent or given up, so sending picks up where it
//! was after a restart, from the maintenance pass every minute. A try that may have posted before
//! the server stopped, and kept nothing, first looks for its post in their direct message
//! (`im:history`) by the metadata each carries, and keeps that one rather than send a second.
use super::{
    one,
    storage::{
        deliveries::{Delivered, DeliveryStore, Due},
        groups::{GroupStore, Member, Writing},
    },
};
use crate::{
    api::types::{Group, GroupEntry},
    backend::{
        automation,
        changes::ChangeStore,
        compose,
        files::{self, FileStore},
        initials, live, model, reply, sender,
        storage::{DOMAIN, conversations::ConversationStore},
    },
    integrations::messages::{self, ID},
};
use dispatch_core::{
    Code, Error, Result, State,
    accounts::Context,
    db::{Store, now},
    ensure,
    manifest::{Maintenance, Upkeep},
    server::{cache::DataDomain, http::route::Dsp},
};
use dispatch_slack::kit::{self, Bot, Queue};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Every minute, what's due to go in each DSP: what a restart left, and what's tried again.
pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: pass,
};
/// The most people a group may have: as many as are listed to message.
pub const PEOPLE_MOST: usize = 2000;
/// The longest a group's name may be, in characters.
pub const NAME_MOST: usize = 100;
/// How long a try holds its message, in milliseconds: longer than uploading its photos and
/// waiting out Slack asking to slow down take.
const CLAIM_MS: i64 = 15 * 60 * 1000;
/// How long a failed try waits before the next, in milliseconds: given up after the last.
const RETRIES_MS: &[i64] = &[60 * 1000, 5 * 60 * 1000, 15 * 60 * 1000];
/// How long a message waits, uncounted, while Slack asks Dispatch to slow down for longer than a
/// patient bot waits itself, in milliseconds: as long again.
const SLOWED_MS: i64 = 2 * 60 * 1000;
/// How long a message waits, uncounted, for Slack to be updated or reconnected in its workspace,
/// in milliseconds.
const WAIT_MS: i64 = 5 * 60 * 1000;
/// How long after a group message is written it may still go to its people, in milliseconds: a
/// wave running late has moved on by then. One not sent by then is given up.
const FRESH_MS: i64 = 2 * 60 * 60 * 1000;
/// Why a message given up for that wasn't sent.
const TOO_LATE: &str = "communications_expired";
/// What a try fails with where it can't go: Communications is off in the workspace, or the person
/// is no longer there.
const OFF: Code = Code::new("communications_off");
const GONE: Code = Code::new("communications_contact_not_found");
/// What each post carries, as Slack's message metadata, to be found again by.
const EVENT: &str = "dispatch_group_message";
/// How a failure is reported.
const FAILED: &str = "communications_group_send_failed";

/// Makes a group of `people`, each a workspace and a member's ID there, named `name`, by the
/// member `c`, with what they wrote and the photos they added, due to go to each: the group, as
/// the list reads it. Each person gets it once: two accounts of one person are one.
#[allow(clippy::too_many_arguments)]
pub async fn create(
    state: &Arc<State>,
    c: &Context,
    access: Dsp,
    name: &str,
    people: &[(String, String)],
    written: &str,
    photos: &[String],
) -> Result<Group> {
    let written = compose::checked(written, photos, false, compose::SLACK)?.to_owned();
    let name = name.trim().to_owned();
    ensure(
        !name.is_empty()
            && name.chars().count() <= NAME_MOST
            && !people.is_empty()
            && people.len() <= PEOPLE_MOST,
        "invalid_input",
        400,
    )?;
    let dsp = c.dsp.id.clone();
    let (shared, c, asked, photos) = (state.clone(), c.clone(), people.to_vec(), photos.to_vec());
    let group = state
        .run_scoped(dsp.clone(), DOMAIN, move |db| {
            let c = access.revalidate(db, &c)?;
            let dsp = c.dsp.id.as_str();
            let members = reachable(db, &shared, dsp, &asked)?;
            let user = &c.acting;
            let letters = initials::of(&user.first_name, &user.last_name);
            let writing = Writing {
                text: &written,
                by: &user.id,
                name: &sender::name(user),
                initials: letters.as_deref(),
                photos: &photos,
            };
            let kept = db.create_communications_group(dsp, &name, &members, &writing)?;
            one(db, &shared, dsp, &kept.id)
        })
        .await?;
    live::changed(state, &dsp);
    Ok(group)
}

/// `asked`, each a workspace and a member's ID there, as a group's people: each an active member
/// of a workspace where Communications works, under the name Slack gives them, each person once.
fn reachable(
    db: &Store,
    state: &State,
    dsp: &str,
    asked: &[(String, String)],
) -> Result<Vec<Member>> {
    let on = kit::workspaces_on(db, dsp, ID)?;
    let members: HashMap<(String, String), String> = kit::members(db, dsp)?
        .into_iter()
        .filter(|(team, member)| member.active && on.contains(team))
        .map(|(team, member)| ((team, member.user), member.name))
        .collect();
    let everyone = dispatch_core::manifest::people::everyone(db, state, dsp)?;
    let mut seen = HashSet::new();
    let mut listed = Vec::new();
    for (team, user) in asked {
        let name = members
            .get(&(team.clone(), user.clone()))
            .ok_or_else(|| Error::new("communications_contact_not_found", 404))?;
        let id = kit::member_id(team, user);
        let person = everyone
            .holding(kit::SOURCE, &id)
            .map(|person| person.code.clone());
        if seen.insert(person.unwrap_or(id)) {
            listed.push(Member {
                team: team.clone(),
                user: user.clone(),
                name: name.clone(),
            });
        }
    }
    Ok(listed)
}

/// Writes the group `id` what the member `c` wrote, with the photos they added, due to go to the
/// same people: the message, as the group's page reads it.
pub async fn again(
    state: &Arc<State>,
    c: &Context,
    access: Dsp,
    id: &str,
    written: &str,
    photos: &[String],
) -> Result<GroupEntry> {
    let written = compose::checked(written, photos, false, compose::SLACK)?.to_owned();
    let dsp = c.dsp.id.clone();
    let (shared, c, group, photos) = (state.clone(), c.clone(), id.to_owned(), photos.to_vec());
    let entry = state
        .run_scoped(dsp.clone(), DOMAIN, move |db| {
            let c = access.revalidate(db, &c)?;
            let dsp = c.dsp.id.as_str();
            let user = &c.acting;
            let letters = initials::of(&user.first_name, &user.last_name);
            let writing = Writing {
                text: &written,
                by: &user.id,
                name: &sender::name(user),
                initials: letters.as_deref(),
                photos: &photos,
            };
            let message = db.add_communications_group_message(dsp, &group, &writing)?;
            let opened = super::opened(db, &shared, dsp, &group, None)?;
            opened
                .entries
                .into_iter()
                .find(|entry| entry.id == message)
                .ok_or_else(|| Error::new("communications_group_not_found", 404))
        })
        .await?;
    live::changed(state, &dsp);
    Ok(entry)
}

/// Sends what's due in the DSP soon, in the background.
pub fn send_soon(state: &Arc<State>, dsp: &str) {
    let (state, dsp) = (state.clone(), dsp.to_owned());
    tokio::spawn(async move {
        // Spread simultaneous maintenance and automation starts over one posting interval.
        let mut hash = DefaultHasher::new();
        dsp.hash(&mut hash);
        tokio::time::sleep(Duration::from_millis(hash.finish() % 2000)).await;
        drain(&state, &dsp).await;
    });
}
/// Each DSP sends what's due on its own, so one with much to send, or waiting on Slack, holds up
/// no other.
fn pass(state: Arc<State>, _: bool) -> Upkeep {
    Box::pin(async move {
        for dsp in kit::dsps(&state, FAILED).await {
            send_soon(&state, &dsp);
        }
    })
}

/// One sender per workspace. A request that arrives while it finishes runs another pass.
#[derive(Default)]
struct Sending {
    wanted: AtomicBool,
    // Replacing the sender cancels the previous wakeup. No lock is held while sleeping.
    running: tokio::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}
type Workspace = (String, String);
static SENDING: LazyLock<Mutex<HashMap<Workspace, Arc<Sending>>>> = LazyLock::new(Default::default);

pub fn forgotten(dsp: &str) {
    SENDING
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|(of, _), _| of != dsp);
}

pub(crate) const POST: &str = "chat.postMessage";
pub(crate) const OPEN: &str = "conversations.open";

fn throttled(dsp: &str, team: &str, method: &str, error: Error, unposted: bool) -> Outcome {
    Outcome::Later {
        reason: error.code,
        at: Bot::cooldown_until(dsp, team, method).unwrap_or_else(|| now() + SLOWED_MS),
        counted: false,
        unposted,
    }
}

/// Start each workspace independently. Include disconnected workspaces so their pending
/// messages still get the usual retry, recovery and expiry handling.
pub(crate) async fn drain(state: &Arc<State>, dsp: &str) {
    expire(state, dsp).await;
    let at = dsp.to_owned();
    let due = state
        .read(move |db| Deliveries::due(db, &at, now(), Deliveries::BATCH))
        .await;
    let due = match due {
        Ok(due) => due,
        Err(error) => return kit::failed(FAILED, Some(dsp), &error),
    };
    futures_util::future::join_all(due.iter().map(|item| workspace(state, dsp, &item.team))).await;
}

async fn workspace(state: &Arc<State>, dsp: &str, team: &str) {
    let sending = SENDING
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .entry((dsp.to_owned(), team.to_owned()))
        .or_default()
        .clone();
    sending.wanted.store(true, Ordering::SeqCst);
    loop {
        let Ok(mut running) = sending.running.try_lock() else {
            return;
        };
        if !sending.wanted.swap(false, Ordering::SeqCst) {
            drop(running);
            if sending.wanted.load(Ordering::SeqCst) {
                continue;
            }
            return;
        }
        match due(state, dsp, team).await {
            Ok(next) => *running = next.map(|at| wake_at(state, dsp, team, at)),
            Err(error) => kit::failed(FAILED, Some(dsp), &error),
        }
    }
}

/// Keep one timer per idle workspace. Ready work can still take the sender
/// immediately. Forgetting a DSP drops its timer without keeping the server alive.
fn wake_at(state: &Arc<State>, dsp: &str, team: &str, at: i64) -> tokio::sync::oneshot::Sender<()> {
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let (state, dsp, team) = (Arc::downgrade(state), dsp.to_owned(), team.to_owned());
    tokio::spawn(async move {
        let wait = Duration::from_millis(at.saturating_sub(now()).max(0) as u64);
        if tokio::time::timeout(wait, cancelled).await.is_err()
            && let Some(state) = state.upgrade()
        {
            workspace(&state, &dsp, &team).await;
        }
    });
    cancel
}

/// The earliest deferred, unclaimed retry across both queues. Read it at the
/// same instant used to decide there is nothing left to send now.
fn retry_at(db: &Store, dsp: &str, team: &str, at: i64) -> Result<Option<i64>> {
    let retry = db.dsp(dsp)?.one_as::<(i64,)>(
        &format!(
            "SELECT due_at FROM communications_automated_chat WHERE team_id=?1 AND due_at>?2 \
             AND {} AND claimed_until IS NULL \
             UNION ALL SELECT due_at FROM communications_deliveries WHERE team_id=?1 AND due_at>?2 \
             AND status='waiting' AND claimed_until IS NULL ORDER BY due_at LIMIT 1",
            automation::chat::WAITING
        ),
        rusqlite::params![team, at],
    )?;
    Ok(retry.map(|(at,)| at))
}

/// Pick just one at a time, so no claim ages while other people get their messages.
async fn due(state: &Arc<State>, dsp: &str, team: &str) -> Result<Option<i64>> {
    let mut last = None;
    loop {
        let (at, team) = (dsp.to_owned(), team.to_owned());
        let (first, before, retry) = state
            .read(move |db| {
                let time = now();
                let first = next(db, &at, &team, time)?;
                let retry = if first.is_none() {
                    retry_at(db, &at, &team, time)?
                } else {
                    None
                };
                Ok((first, db.communications_revision(&at, None)?, retry))
            })
            .await?;
        let Some(first) = first else {
            return Ok(retry);
        };
        let key = (first.message.clone(), first.user.clone(), first.due_at);
        if last.as_ref() == Some(&key) {
            return Ok(None);
        }
        kit::try_item::<Deliveries>(state, dsp, first).await;
        let at = dsp.to_owned();
        let after = state
            .read(move |db| db.communications_revision(&at, None))
            .await;
        if after.ok() != Some(before) {
            live::changed(state, dsp);
        }
        last = Some(key);
    }
}

/// Gives up each of the DSP's messages not sent one of its people within `FRESH_MS` of being
/// written, telling the pages waiting.
async fn expire(state: &Arc<State>, dsp: &str) {
    let (at, before) = (dsp.to_owned(), now() - FRESH_MS);
    let stale = state
        .read(move |db| db.stale_communications_deliveries(&at, before, now()))
        .await;
    match stale {
        Ok(false) => return,
        Ok(true) => {}
        Err(error) => return kit::failed(FAILED, Some(dsp), &error),
    }
    let at = dsp.to_owned();
    let expired = state
        .run_scoped(dsp, DOMAIN, move |db| {
            db.expire_communications_deliveries(&at, before, now(), TOO_LATE)
        })
        .await;
    match expired {
        Ok(()) => live::changed(state, dsp),
        Err(error) => kit::failed(FAILED, Some(dsp), &error),
    }
}

fn next(db: &Store, dsp: &str, team: &str, at: i64) -> Result<Option<Due>> {
    if !db.feature_enabled(dsp, crate::FEATURE.name)? {
        return Ok(None);
    }
    let group = db
        .due_communications_deliveries(dsp, team, at, at - FRESH_MS, 1)?
        .pop();
    let chat = automation::chat::due(db, dsp, team, at)?;
    Ok(group
        .into_iter()
        .chain(chat)
        .min_by_key(|item| (item.due_at, item.written)))
}

/// What trying to send a group message to one of its people came to.
pub enum Outcome {
    /// It's in their direct message, under their name in Slack now.
    Sent {
        name: String,
        channel: String,
        ts: String,
        at: i64,
        photos: Vec<(String, String)>,
    },
    /// Tried again at `at`, counted as a failure or not; `unposted` once it's known nothing of it
    /// is in Slack, so the next try needn't look for an earlier post.
    Later {
        reason: String,
        at: i64,
        counted: bool,
        unposted: bool,
    },
    Failed {
        reason: String,
    },
}

/// Each group message going to each of its people, while Communications is on for the DSP.
struct Deliveries;
impl Queue for Deliveries {
    type Item = Due;
    /// Since when an earlier try may have posted it, if one may have.
    type Claimed = Option<i64>;
    type Outcome = Outcome;
    // One per workspace, including those disconnected since the message was written.
    const BATCH: usize = usize::MAX;
    const CLAIM_MS: i64 = CLAIM_MS;
    const FAILED: &'static str = FAILED;
    const CHANGES: Option<DataDomain> = Some(DOMAIN);

    fn due(db: &Store, dsp: &str, at: i64, most: usize) -> Result<Vec<Due>> {
        if !db.feature_enabled(dsp, crate::FEATURE.name)? {
            return Ok(Vec::new());
        }
        let teams: Vec<(String,)> = db.dsp(dsp)?.query_as(
            &format!(
                "SELECT team_id FROM communications_deliveries WHERE status='waiting' AND due_at<=?1 \
                 AND coalesce(claimed_until,0)<=?1 UNION SELECT team_id FROM communications_automated_chat \
                 WHERE {} AND due_at<=?1 AND coalesce(claimed_until,0)<=?1",
                automation::chat::WAITING
            ),
            [at],
        )?;
        let mut due = Vec::new();
        for (team,) in teams.into_iter().take(most) {
            if let Some(item) = next(db, dsp, &team, at)? {
                due.push(item);
            }
        }
        Ok(due)
    }
    fn claim(
        db: &Store,
        dsp: &str,
        item: &Due,
        at: i64,
        until: i64,
    ) -> Result<Option<Option<i64>>> {
        if !db.feature_enabled(dsp, crate::FEATURE.name)? {
            return Ok(None);
        }
        if item.chat.is_some() {
            return automation::chat::claim(db, dsp, &item.message, at, until);
        }
        db.claim_communications_delivery(dsp, item, at, until)
    }
    async fn try_one(state: &Arc<State>, dsp: &str, item: &Due, since: Option<i64>) -> Outcome {
        // Whether nothing of it is in Slack should this try fail: not once an earlier try may
        // have posted it until it's looked for, nor once this one posts.
        let mut unposted = since.is_none();
        match deliver(state, dsp, item, since, &mut unposted).await {
            Ok(outcome) => outcome,
            Err(error) => failure(item, &error, unposted),
        }
    }
    fn finish(db: &Store, dsp: &str, item: &Due, outcome: &Outcome, _: i64) -> Result<()> {
        if let Some(chat) = &item.chat {
            return chat.finish(db, dsp, item, outcome);
        }
        match outcome {
            Outcome::Sent {
                name,
                channel,
                ts,
                at,
                photos,
            } => {
                let delivered = Delivered {
                    channel,
                    ts,
                    at: *at,
                    photos,
                };
                db.deliver_communications_message(dsp, item, name, &delivered)
            }
            Outcome::Later {
                reason,
                at,
                counted,
                unposted,
            } => db.retry_communications_delivery(dsp, item, *at, reason, *counted, *unposted),
            Outcome::Failed { reason } => db.fail_communications_delivery(dsp, item, reason),
        }
    }
}

/// Check the exact workspace and account. An automation rechecks after any waits to open
/// the DM or recover an earlier attempt, immediately before posting.
fn recipient(db: &Store, dsp: &str, item: &Due) -> Result<String> {
    ensure(
        db.feature_enabled(dsp, crate::FEATURE.name)?,
        OFF.as_str(),
        409,
    )?;
    let workspace = kit::workspaces(db, dsp)?
        .into_iter()
        .find(|workspace| workspace.team == item.team)
        .ok_or_else(|| Error::new(kit::NOT_CONNECTED.as_str(), 404))?;
    ensure(!workspace.broken, kit::CONNECTION_BROKEN.as_str(), 409)?;
    ensure(
        kit::workspaces_on(db, dsp, ID)?.contains(&item.team),
        OFF.as_str(),
        409,
    )?;
    if item.chat.is_some() {
        ensure(
            messages::approved(&workspace),
            kit::NEEDS_UPDATE.as_str(),
            409,
        )?;
    }
    kit::members(db, dsp)?
        .into_iter()
        .find(|(team, member)| *team == item.team && member.user == item.user && member.active)
        .map(|(_, member)| member.name)
        .ok_or_else(|| Error::new(GONE.as_str(), 404))
}

struct Post {
    text: String,
    name: String,
    email: Option<String>,
    initials: Option<String>,
    photos: Vec<files::File>,
    uploaded: Vec<(String, String)>,
}

fn prepare(db: &Store, dsp: &str, item: &Due) -> Result<Post> {
    if let Some(chat) = &item.chat {
        return Ok(Post {
            text: chat.body.clone(),
            name: chat.name.clone(),
            email: None,
            initials: None,
            photos: Vec::new(),
            uploaded: Vec::new(),
        });
    }
    let message = db
        .communications_group_message(dsp, &item.message)?
        .ok_or_else(|| Error::new("communications_group_not_found", 404))?;
    let email = db
        .members(dsp)?
        .into_iter()
        .find(|each| each.user_id == message.sent_by)
        .map(|each| each.email);
    Ok(Post {
        text: message.text,
        name: message.sender_name,
        email,
        initials: message.sender_initials,
        photos: db.communications_group_files(dsp, std::slice::from_ref(&item.message))?,
        uploaded: db.communications_group_uploads(dsp, &item.message, &item.team)?,
    })
}

/// Opens the DM if needed, recovers a possible post before sending and never starts a
/// new post past its deadline. `unposted` tells the next attempt whether to search Slack.
async fn deliver(
    state: &Arc<State>,
    dsp: &str,
    item: &Due,
    since: Option<i64>,
    unposted: &mut bool,
) -> Result<Outcome> {
    let (event, deadline) = match &item.chat {
        Some(chat) => ("dispatch_automated_message", chat.until),
        None => (EVENT, item.written + FRESH_MS),
    };
    let too_late = || Outcome::Failed {
        reason: TOO_LATE.into(),
    };
    if since.is_none() && now() >= deadline {
        return Ok(too_late());
    }
    let (at, due) = (dsp.to_owned(), item.clone());
    let (message, member, channel) = state
        .read(move |db| {
            let member = recipient(db, &at, &due)?;
            let channel = db
                .communications_conversation_with(&at, &due.team, &due.user)?
                .map(|conversation| conversation.channel);
            Ok((prepare(db, &at, &due)?, member, channel))
        })
        .await?;
    // A throttled DM open returns to the queue so known channels can still post.
    let (at, due) = (dsp.to_owned(), item.clone());
    let bot = Bot::new(state, dsp, &item.team)
        .patient()
        .before_call(move |db| recipient(db, &at, &due).map(drop));
    let channel = match channel {
        Some(channel) => channel,
        None => match reply::opened(&bot, &item.user).await {
            Err(error) if error.is(kit::RATE_LIMITED) => {
                return Ok(throttled(dsp, &item.team, OPEN, error, *unposted));
            }
            result => result?,
        },
    };
    let mut shown: Vec<(String, String, String)> = Vec::new();
    for photo in &message.photos {
        let slack_id = match message.uploaded.iter().find(|(file, _)| *file == photo.id) {
            Some((_, slack_id)) => slack_id.clone(),
            None => upload(state, &bot, &item.message, photo).await?,
        };
        shown.push((photo.id.clone(), slack_id, photo.name.clone()));
    }
    let sent = |ts: String| -> Result<Outcome> {
        Ok(Outcome::Sent {
            name: member.clone(),
            channel: channel.clone(),
            at: model::millis(&ts).ok_or_else(|| Error::new("slack_refused", 502))?,
            ts,
            photos: shown
                .iter()
                .map(|(photo, slack_id, _)| (photo.clone(), slack_id.clone()))
                .collect(),
        })
    };
    if let Some(since) = since
        && let Some(ts) = reply::posted(&bot, &channel, event, &item.message, since).await?
    {
        return sent(ts);
    }
    *unposted = true;
    if now() >= deadline {
        return Ok(too_late());
    }
    let identity = sender::named(
        state,
        dsp,
        &item.team,
        &message.name,
        message.email.as_deref(),
        message.initials.as_deref(),
    )
    .await;
    let mut args = reply::message(&channel, &message.text, &shown, &identity);
    args["metadata"] = reply::tag(event, &item.message);
    // Check again after any pacing delay, including a token renewal or a photo retry.
    let (at, due) = (dsp.to_owned(), item.clone());
    let poster = Bot::new(state, dsp, &item.team)
        .until(deadline)
        .before_call(move |db| recipient(db, &at, &due).map(drop));
    *unposted = false;
    let answer = match reply::post(&poster, &args, !shown.is_empty()).await {
        Err(error) if error.is(kit::PAST_DEADLINE) => return Ok(too_late()),
        // Slack took nothing, and no earlier try's post is there: the next needn't look for one.
        Err(error) if error.is(kit::RATE_LIMITED) => {
            return Ok(throttled(dsp, &item.team, POST, error, true));
        }
        answer => answer?,
    };
    sent(answer["ts"].as_str().unwrap_or_default().to_owned())
}

/// Uploads the group message's photo to the bot's workspace, shared nowhere, and keeps Slack's
/// ID of it there, for each of its people there to be shown it: that ID.
async fn upload(
    state: &Arc<State>,
    bot: &Bot,
    message: &str,
    photo: &files::File,
) -> Result<String> {
    let sha256 = photo.sha256.as_deref().unwrap_or_default();
    let bytes = files::read(state, &bot.dsp, sha256).await?;
    let slack_id = bot.upload(&photo.name, photo.size as u64, bytes).await?;
    let (dsp, team, of, file, kept) = (
        bot.dsp.clone(),
        bot.team.clone(),
        message.to_owned(),
        photo.id.clone(),
        slack_id.clone(),
    );
    state
        .run_scoped(bot.dsp.clone(), DOMAIN, move |db| {
            db.add_communications_group_upload(&dsp, &of, &team, &file, &kept)
        })
        .await?;
    Ok(slack_id)
}

/// What `error` makes of trying `item`, `unposted` when nothing of it is in Slack: waited out
/// while Slack asks Dispatch to slow down, its workspace needs Slack updated or reconnected, or
/// until the DSP disabled meanwhile is enabled; given up where it can't go; or tried again later,
/// and given up after the last try.
fn failure(item: &Due, error: &Error, unposted: bool) -> Outcome {
    let code = error.code.clone();
    let waited = if error.is(kit::RATE_LIMITED) {
        Some(SLOWED_MS)
    } else if error.is_any(&[
        kit::NEEDS_UPDATE,
        kit::CONNECTION_BROKEN,
        kit::NOT_CONNECTED,
    ]) {
        Some(WAIT_MS)
    } else {
        None
    };
    if let Some(waited) = waited {
        return Outcome::Later {
            reason: code,
            at: now() + waited,
            counted: false,
            unposted,
        };
    }
    if error.is(Code::DspUnavailable) {
        return Outcome::Later {
            reason: code,
            at: now(),
            counted: false,
            unposted,
        };
    }
    match RETRIES_MS.get(item.attempts.max(0) as usize) {
        Some(after) if !error.is_any(&[OFF, GONE]) => Outcome::Later {
            reason: code,
            at: now() + after,
            counted: true,
            unposted,
        },
        _ => Outcome::Failed { reason: code },
    }
}
