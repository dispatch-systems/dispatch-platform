//! Slack's conversations as the DSP's pages read them: who each is with, as Driver Match knows
//! them, else as their Slack profile last named them; each message with who at the DSP sent it, its
//! files and the group it went to; and the workspaces they're in. The latest answered and the
//! groups among them, of every workspace or one, fifty at a time, and those found by a name typed;
//! a conversation's messages the latest fifty at a time, in the order written, or for `windows`
//! a bounded window of them around a place. The list of every kind, with those waiting, is
//! `inbox`'s.
use super::{
    files::{File, FileStore},
    storage::{
        conversations::{Conversation as StoredConversation, ConversationStore},
        messages::{Message as StoredMessage, MessageStore},
    },
};
use crate::{
    api::types::{
        CommunicationsWorkspace, Conversation, ConversationMessages, Conversations, Group, Message,
        MessageFile, MessageGroup,
    },
    backend::{
        bytes, compose, elsewhere,
        groups::{
            self,
            storage::groups::{Answered, GroupStore},
        },
        model::{self, ConversationKind, Direction, FileStatus, PAGE},
        people::People,
        search, today,
        windows::Window,
    },
    integrations::messages::{self, ID},
};
use dispatch_core::{Error, Result, State, db::Store, ensure};
use dispatch_slack::kit;
use std::collections::HashMap;

/// `kept` as its pages read them, each with its latest message.
pub fn conversations(
    db: &Store,
    people: &People,
    dsp: &str,
    kept: Vec<StoredConversation>,
) -> Result<Vec<Conversation>> {
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = kept
        .iter()
        .map(|conversation| conversation.id.clone())
        .collect();
    let last = db.latest_communications_messages(dsp, &ids)?;
    let of: Vec<String> = last
        .iter()
        .map(|message| message.conversation.clone())
        .collect();
    let mut latest: HashMap<String, Message> = of
        .into_iter()
        .zip(messages(db, people, dsp, last)?)
        .collect();
    Ok(kept
        .into_iter()
        .map(|conversation| {
            let last = latest.remove(&conversation.id);
            header(people, conversation, last)
        })
        .collect())
}

/// The conversation with its latest message, if any.
fn header(
    people: &People,
    conversation: StoredConversation,
    last: Option<Message>,
) -> Conversation {
    Conversation {
        with: people.correspondent(&conversation.team, &conversation.user, &conversation.name),
        last,
        id: conversation.id,
        kind: ConversationKind::Slack,
        team_id: Some(conversation.team),
        number: None,
        driver_id: None,
        contact: false,
        added: false,
        blocked: false,
        state: conversation.state,
        waiting_since: conversation.waiting_since,
        last_at: conversation.last_at,
        matched: Vec::new(),
        group_id: conversation.group,
    }
}

/// `kept` as its pages read them, each with its files.
pub fn messages(
    db: &Store,
    people: &People,
    dsp: &str,
    kept: Vec<StoredMessage>,
) -> Result<Vec<Message>> {
    let ids: Vec<String> = kept.iter().map(|message| message.id.clone()).collect();
    let mut files = attached(db.communications_files(dsp, &ids)?, |file| {
        file.message.clone()
    });
    // The groups the DSP's went to.
    let sent_to: Vec<String> = kept
        .iter()
        .filter(|message| message.direction == Direction::Out)
        .filter_map(|message| message.group.clone())
        .collect();
    let groups: HashMap<String, String> = if sent_to.is_empty() {
        HashMap::new()
    } else {
        db.communications_groups(dsp, &sent_to)?
            .into_iter()
            .map(|group| (group.id, group.name))
            .collect()
    };
    Ok(kept
        .into_iter()
        .map(|message| Message {
            sender: people.sender(&message),
            files: files.remove(&message.id).unwrap_or_default(),
            gif: message.gif.clone(),
            group: message
                .group
                .as_ref()
                .filter(|_| message.direction == Direction::Out)
                .and_then(|id| {
                    Some(MessageGroup {
                        name: groups.get(id)?.clone(),
                        id: id.clone(),
                    })
                }),
            in_thread: message
                .thread_ts
                .as_ref()
                .is_some_and(|thread| *thread != message.ts),
            id: message.id,
            ts: message.ts,
            direction: message.direction,
            text: message.text,
            at: message.at,
            edited_at: message.edited_at,
            status: None,
            error: None,
            number: None,
            moved: false,
        })
        .collect())
}

/// `files` as a message shows them, by what `of` says they're attached to.
pub fn attached(
    files: Vec<File>,
    of: impl Fn(&File) -> Option<String>,
) -> HashMap<String, Vec<MessageFile>> {
    let mut attached: HashMap<String, Vec<MessageFile>> = HashMap::new();
    for file in files {
        let to = of(&file).unwrap_or_default();
        let File {
            id,
            name,
            mime,
            size,
            status,
            sha256,
            ..
        } = file;
        let version = sha256
            .filter(|_| status == FileStatus::Kept)
            .map(|sha256| bytes::version(&sha256));
        attached.entry(to).or_default().push(MessageFile {
            id,
            name,
            mime,
            size,
            status,
            version,
            preview: false,
        });
    }
    attached
}

/// The answered conversations not listed under a group, and the groups nothing under waits in,
/// as the page reads them: of the workspace `team` or every one, before `before`, a page of them,
/// and whether there are more.
pub fn answered(
    db: &Store,
    people: &People,
    dsp: &str,
    team: Option<&str>,
    before: Option<(i64, &str)>,
) -> Result<(Vec<Conversation>, Vec<Group>, bool)> {
    let mut rows = db.answered_communications(dsp, team, before, PAGE + 1)?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    let (mut conversations, mut found) = (Vec::new(), Vec::new());
    for row in rows {
        match row {
            Answered::Conversation(id) => conversations.push(id),
            Answered::Group(id) => found.push(id),
        }
    }
    let mut kept = if conversations.is_empty() {
        Vec::new()
    } else {
        db.communications_conversations(dsp, &conversations)?
    };
    kept.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| b.id.cmp(&a.id)));
    let mut listed = if found.is_empty() {
        Vec::new()
    } else {
        db.communications_groups(dsp, &found)?
    };
    listed.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| b.id.cmp(&a.id)));
    Ok((
        self::conversations(db, people, dsp, kept)?,
        groups::listed(db, people, dsp, listed)?,
        more,
    ))
}

/// The answered conversations and groups, of the workspace `team` or every one, before `before`,
/// the time last written in and the ID.
pub fn older(
    db: &Store,
    state: &State,
    dsp: &str,
    team: Option<&str>,
    before: (i64, &str),
) -> Result<Conversations> {
    let people = People::read(db, state, dsp)?;
    let (conversations, groups, more) = answered(db, &people, dsp, team, Some(before))?;
    Ok(Conversations {
        conversations,
        groups,
        more,
    })
}
/// A conversation found by a name typed: how like it its name is, and its letters that matched.
type Found = (f64, Vec<(u32, u32)>, StoredConversation);
/// The conversations, of the workspace `team` or every one, whose names are like `typed`, the
/// closest first, fifty at most.
pub fn search(
    db: &Store,
    state: &State,
    dsp: &str,
    team: Option<&str>,
    typed: &str,
) -> Result<Conversations> {
    let people = People::read(db, state, dsp)?;
    let mut found: Vec<Found> = db
        .communications_with_messages(dsp)?
        .into_iter()
        .filter(|conversation| team.is_none_or(|team| conversation.team == team))
        .filter_map(|conversation| {
            let named =
                people.correspondent(&conversation.team, &conversation.user, &conversation.name);
            let (score, matched) = search::matched(typed, &named.name)?;
            Some((score, matched, conversation))
        })
        .collect();
    // The closest first; of those as close, the latest.
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.2.last_at.cmp(&a.2.last_at)));
    found.truncate(PAGE);
    let (marks, kept): (Vec<_>, Vec<_>) = found
        .into_iter()
        .map(|(_, matched, kept)| (matched, kept))
        .unzip();
    let mut conversations = conversations(db, &people, dsp, kept)?;
    for (conversation, matched) in conversations.iter_mut().zip(marks) {
        conversation.matched = matched;
    }
    Ok(Conversations {
        conversations,
        groups: Vec::new(),
        more: false,
    })
}
/// Where a page of a conversation's messages left off, `before`: a message's `ts` in Slack, its
/// seconds, `.` and its microseconds.
pub fn before(value: &str) -> Result<&str> {
    let valid = value.split_once('.').is_some_and(|(seconds, micros)| {
        [seconds, micros]
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    });
    ensure(valid, "invalid_input", 400)?;
    Ok(value)
}
/// The latest message a member was shown, as Done names it (`seen`), its `ts` in Slack as
/// `before` reads one: when it was written, and the `ts`, which places it among those of that
/// millisecond.
pub fn seen(value: &str) -> Result<(i64, &str)> {
    let ts = before(value)?;
    let at = model::millis(ts).ok_or_else(|| Error::new("invalid_input", 400))?;
    Ok((at, ts))
}
/// The conversation `id` and its latest messages, or those before the one Slack knows as
/// `before`, with the route whom it's with drives today and their conversations of each kind.
pub fn opened(
    db: &Store,
    state: &State,
    dsp: &str,
    id: &str,
    before: Option<&str>,
) -> Result<ConversationMessages> {
    let mut read = db.communications_messages(dsp, id, before, PAGE + 1)?;
    let more = read.len() > PAGE;
    if more {
        read.remove(0);
    }
    let people = People::read(db, state, dsp)?;
    assembled(
        db,
        &people,
        dsp,
        id,
        Selection {
            messages: read,
            more,
            includes_latest: false,
        },
    )
}
/// The window of the conversation `id` around `anchor`, a message's `ts` and how many come
/// before it, else its latest, with its latest messages apart from it.
pub(crate) fn window(
    db: &Store,
    people: &People,
    dsp: &str,
    id: &str,
    anchor: Option<(&str, usize)>,
) -> Result<Window> {
    let rows = db.communications_message_window(dsp, id, anchor)?;
    let page = assembled(
        db,
        people,
        dsp,
        id,
        Selection {
            messages: rows.messages,
            more: rows.has_before,
            includes_latest: !rows.has_after,
        },
    )?;
    let latest = if rows.has_after {
        let read = db.communications_messages(dsp, id, None, PAGE)?;
        messages(db, people, dsp, read)?
    } else {
        // Even an anchored window fills from the left when it reaches the end.
        let start = page.messages.len().saturating_sub(PAGE);
        page.messages[start..].to_vec()
    };
    Ok(Window {
        page,
        latest,
        latest_workdays: Vec::new(),
        has_before: rows.has_before,
        has_after: rows.has_after,
    })
}

struct Selection {
    messages: Vec<StoredMessage>,
    more: bool,
    /// Only a window reaching the end establishes the latest message or its absence.
    includes_latest: bool,
}

/// The conversation `id` with the messages selected of it, a page's or a window's, and
/// what `opened` says of whom it's with.
fn assembled(
    db: &Store,
    people: &People,
    dsp: &str,
    id: &str,
    selection: Selection,
) -> Result<ConversationMessages> {
    let kept = found(db, dsp, id)?;
    // With someone Driver Match knows, the route they drive today, for its van, whether they're
    // working, and their conversations of each kind.
    let ((today, working), elsewhere) = match people.member_of(&kept.team, &kept.user) {
        Some(person) => (
            today::of_working(db, dsp, person)?,
            elsewhere::of(db, dsp, person)?,
        ),
        None => ((None, false), Vec::new()),
    };
    let (conversation, messages) = if selection.includes_latest {
        let messages = messages(db, people, dsp, selection.messages)?;
        let conversation = header(people, kept, messages.last().cloned());
        (conversation, messages)
    } else {
        let conversation = conversations(db, people, dsp, vec![kept])?.remove(0);
        (conversation, messages(db, people, dsp, selection.messages)?)
    };
    Ok(ConversationMessages {
        conversation,
        messages,
        more: selection.more,
        today,
        working,
        elsewhere,
        workdays: Vec::new(),
        limits: compose::SLACK.into(),
    })
}
/// The DSP's Slack conversation `id`.
pub(crate) fn found(db: &Store, dsp: &str, id: &str) -> Result<StoredConversation> {
    db.communications_conversation(dsp, id)?
        .ok_or_else(|| Error::new("communications_conversation_not_found", 404))
}
/// The conversation `id` as its pages read it.
pub fn one(db: &Store, state: &State, dsp: &str, id: &str) -> Result<Conversation> {
    let kept = found(db, dsp, id)?;
    let people = People::read(db, state, dsp)?;
    Ok(conversations(db, &people, dsp, vec![kept])?.remove(0))
}
/// What the page calls a workspace: its name in Dispatch, else its name in Slack.
pub fn named(workspace: &kit::Workspace) -> String {
    workspace
        .label
        .clone()
        .unwrap_or_else(|| workspace.name.clone())
}
/// The DSP's workspaces, by name, each with whether Communications works there, the address of
/// the app's Messages tab in it, whether it needs updating for Communications, and its logo's
/// version.
pub fn workspaces(db: &Store, dsp: &str) -> Result<Vec<CommunicationsWorkspace>> {
    let on = kit::workspaces_on(db, dsp, ID)?;
    let mut logos = kit::logos(db, dsp)?;
    Ok(kit::workspaces(db, dsp)?
        .into_iter()
        .map(|workspace| {
            let on = on.contains(&workspace.team);
            CommunicationsWorkspace {
                on,
                needs_update: on && !messages::approved(&workspace),
                logo: logos.remove(&workspace.team),
                chat_link: format!(
                    "https://slack.com/app_redirect?app={}&team={}",
                    workspace.app, workspace.team
                ),
                name: named(&workspace),
                team_id: workspace.team,
            }
        })
        .collect())
}
