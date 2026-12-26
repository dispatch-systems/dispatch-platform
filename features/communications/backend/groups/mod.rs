//! Messaging a group: one message to many members of the DSP's workspaces, each getting it in
//! their own direct message with the app under the name and photo of whoever sent it, and their
//! answers read together. A group is listed among the conversations; the conversations of its
//! people are listed under it while it's what the DSP last wrote to them in and all they wait on
//! answers a message to a group. An answer is what one of them wrote after a message to the
//! group, until the DSP next writes to them alone.
pub(crate) mod choices;
pub(crate) mod send;
pub(crate) mod storage;

use super::{
    compose::SLACK,
    model::PAGE,
    people::People,
    slack::{
        conversations,
        files::FileStore,
        storage::{
            conversations::{Conversation, ConversationStore},
            messages::Message,
        },
    },
};
use crate::api::types::{
    Group, GroupEntry, GroupMessages, GroupPeople, GroupPerson, GroupProgress,
};
use dispatch_core::{Error, Result, State, db::Store, foundation::names, text_enum};
use std::collections::HashMap;
use storage::groups::{Delivery, DeliveryStatus, GroupMessage, GroupStore, Outline, Progress};

/// How many of a group's people show it, as two faces.
const FACES: usize = 2;

text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/communications/api/generated/"))]
    /// What a group to choose from is: everyone on a route today, a wave of them, a role,
    /// everyone the DSP can message, or a workspace's members.
    pub enum GroupChoiceKind {
        Route => "route",
        Wave => "wave",
        Role => "role",
        Everyone => "everyone",
        Workspace => "workspace",
    }
}
text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/communications/api/generated/"))]
    /// Where a group stands with one of its people: they answered it; or its latest message is
    /// going to them, went, or couldn't.
    pub enum GroupPersonState {
        Replied => "replied",
        Sending => "sending",
        Sent => "sent",
        NotSent => "not_sent",
    }
}
text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/communications/api/generated/"))]
    /// Why a group's latest message wasn't sent one of its people: too late; Slack needs updating
    /// or reconnecting in their workspace; Communications is off there; they're no longer there;
    /// or Slack wouldn't take it.
    pub enum NotSent {
        TooLate => "too_late",
        NeedsUpdate => "needs_update",
        Disconnected => "disconnected",
        Off => "off",
        Gone => "gone",
        Refused => "refused",
    }
}
impl NotSent {
    /// Why a delivery given up for `reason` wasn't sent, as it reads.
    fn of(reason: Option<&str>) -> Self {
        match reason {
            Some("communications_expired") => Self::TooLate,
            Some("slack_needs_update") => Self::NeedsUpdate,
            Some("slack_connection_broken" | "slack_not_connected") => Self::Disconnected,
            Some("communications_off") => Self::Off,
            Some("communications_contact_not_found") => Self::Gone,
            _ => Self::Refused,
        }
    }
}

/// `kept` as the list reads them: how many people each has and the first two, the workspaces
/// they're in, and what was last written in it.
pub fn listed(
    db: &Store,
    people: &People,
    dsp: &str,
    kept: Vec<storage::groups::Group>,
) -> Result<Vec<Group>> {
    summaries(db, people, dsp, kept, &[])
}

fn summaries(
    db: &Store,
    people: &People,
    dsp: &str,
    kept: Vec<storage::groups::Group>,
    history: &[Entry],
) -> Result<Vec<Group>> {
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = kept.iter().map(|group| group.id.clone()).collect();
    let mut outlines: HashMap<String, Outline> = db
        .communications_group_outlines(dsp, &ids, FACES)?
        .into_iter()
        .map(|outline| (outline.group.clone(), outline))
        .collect();
    let sent = db.latest_communications_group_messages(dsp, &ids)?;
    // Only an answer at or after the latest send can be last. Keep ties for `order` and
    // consider every answer in a group with no send.
    let mut since: HashMap<_, _> = ids.iter().map(|id| (id.as_str(), i64::MIN)).collect();
    for message in &sent {
        since.insert(&message.group, message.at);
    }
    let answers = db.latest_communications_answers(dsp, &since)?;
    let reused = match kept.as_slice() {
        [group] => last_in_history(&group.id, history, &sent, &answers),
        _ => None,
    };
    let mut last: HashMap<String, Entry> = HashMap::new();
    if reused.is_none() {
        for entry in entries(db, people, dsp, sent, answers)? {
            let later = last
                .get(&entry.0)
                .is_none_or(|kept| order(&entry) > order(kept));
            if later {
                last.insert(entry.0.clone(), entry);
            }
        }
    }
    Ok(kept
        .into_iter()
        .map(|group| {
            let outline = outlines.remove(&group.id).unwrap_or_default();
            Group {
                people: outline.people,
                faces: outline
                    .faces
                    .iter()
                    .map(|member| people.correspondent(&member.team, &member.user, &member.name))
                    .collect(),
                team_ids: outline.teams,
                state: group.state,
                waiting_since: group.waiting_since,
                last_at: group.last_at,
                last: reused
                    .cloned()
                    .or_else(|| last.remove(&group.id).map(|(_, _, entry)| entry)),
                name: group.name,
                id: group.id,
            }
        })
        .collect())
}

type Entry = (String, String, GroupEntry);

/// Only the first page of one group can supply these details. Both latest queries still
/// select and validate their rows. If even the losing row fell off the page, read both
/// from storage as usual so its files and progress are checked too.
fn last_in_history<'a>(
    id: &str,
    history: &'a [Entry],
    sent: &[GroupMessage],
    answers: &[Message],
) -> Option<&'a GroupEntry> {
    let newest = history.last()?;
    if newest.0 != id || sent.len() > 1 || answers.len() > 1 {
        return None;
    }
    let mut last = None;
    if let [message] = sent {
        last = Some(history.iter().rfind(|row| {
            let (group, _, entry) = row;
            *group == message.group
                && group == id
                && order(row) == (message.at, "", &message.id)
                && entry.text == message.text
                && entry.sender.as_ref().is_some_and(|sender| {
                    sender.user_id.as_ref() == Some(&message.sent_by)
                        && sender.name == message.sender_name
                })
        })?);
    }
    if let [message] = answers {
        // A missing writer leaves a conversation ID but no correspondent. Let the
        // independent read handle that damaged history.
        let answer = history.iter().rfind(|row| {
            let (group, _, entry) = row;
            Some(group) == message.group.as_ref()
                && group == id
                && order(row) == (message.at, &message.ts, &message.id)
                && entry.text == message.text
                && entry.edited_at == message.edited_at
                && entry.conversation_id.as_ref() == Some(&message.conversation)
                && entry.from.is_some()
        })?;
        if last.is_none_or(|sent| order(answer) > order(sent)) {
            last = Some(answer);
        }
    }
    let last = last?;
    (order(last) == order(newest)).then_some(&last.2)
}

/// Where an entry of `entries` comes in its group: when it was written, its place in that
/// millisecond, then its ID.
fn order((_, place, entry): &Entry) -> (i64, &str, &str) {
    (entry.at, place, &entry.id)
}

/// The DSP's messages to groups and the answers, as a group's page reads them, each with its
/// group and its place in its millisecond (`storage::groups::place`), in the group's order: the
/// DSP's under who sent them, with their photos and how far each has gone; the answers under who
/// wrote them, with their photos and files and their conversation.
fn entries(
    db: &Store,
    people: &People,
    dsp: &str,
    sent: Vec<GroupMessage>,
    answers: Vec<Message>,
) -> Result<Vec<Entry>> {
    let (mut photos, progress) = if sent.is_empty() {
        (HashMap::new(), HashMap::new())
    } else {
        let ids: Vec<String> = sent.iter().map(|message| message.id.clone()).collect();
        let photos = conversations::attached(db.communications_group_files(dsp, &ids)?, |file| {
            file.group_message.clone()
        });
        let progress: HashMap<String, Progress> = db
            .communications_group_progress(dsp, &ids)?
            .into_iter()
            .collect();
        (photos, progress)
    };
    let (mut files, writers) = if answers.is_empty() {
        (HashMap::new(), HashMap::new())
    } else {
        let ids: Vec<String> = answers.iter().map(|message| message.id.clone()).collect();
        let files = conversations::attached(db.communications_files(dsp, &ids)?, |file| {
            file.message.clone()
        });
        let of: Vec<String> = answers
            .iter()
            .map(|message| message.conversation.clone())
            .collect();
        let writers: HashMap<String, Conversation> = db
            .communications_conversations(dsp, &of)?
            .into_iter()
            .map(|conversation| (conversation.id.clone(), conversation))
            .collect();
        (files, writers)
    };
    let mut entries: Vec<Entry> = sent
        .into_iter()
        .map(|message| {
            let gone = progress.get(&message.id).copied().unwrap_or_default();
            let entry = GroupEntry {
                at: message.at,
                text: message.text,
                edited_at: None,
                files: photos.remove(&message.id).unwrap_or_default(),
                sender: Some(people.sent_by(&message.sent_by, &message.sender_name)),
                progress: Some(GroupProgress {
                    people: gone.people,
                    sent: gone.sent,
                    failed: gone.failed,
                }),
                from: None,
                conversation_id: None,
                id: message.id,
            };
            (message.group, String::new(), entry)
        })
        .collect();
    for message in answers {
        let Some(group) = message.group.clone() else {
            continue;
        };
        let writer = writers.get(&message.conversation);
        entries.push((
            group,
            message.ts,
            GroupEntry {
                at: message.at,
                text: message.text,
                edited_at: message.edited_at,
                files: files.remove(&message.id).unwrap_or_default(),
                sender: None,
                progress: None,
                from: writer.map(|conversation| {
                    people.correspondent(&conversation.team, &conversation.user, &conversation.name)
                }),
                conversation_id: Some(message.conversation),
                id: message.id,
            },
        ));
    }
    entries.sort_by(|a, b| order(a).cmp(&order(b)));
    Ok(entries)
}

/// The group `id` as the list reads it.
pub fn one(db: &Store, state: &State, dsp: &str, id: &str) -> Result<Group> {
    let kept = db
        .communications_group(dsp, id)?
        .ok_or_else(|| Error::new("communications_group_not_found", 404))?;
    let people = People::read(db, state, dsp)?;
    Ok(listed(db, &people, dsp, vec![kept])?.remove(0))
}

/// The group `id` and its latest messages and answers, or those before `before`, the time
/// written and the ID.
pub fn opened(
    db: &Store,
    state: &State,
    dsp: &str,
    id: &str,
    before: Option<(i64, &str)>,
) -> Result<GroupMessages> {
    page(db, state, dsp, id, before, false)
}

/// The unanchored GET holds the shared transition throughout. Its history and summary
/// see the same files, writers and progress. Resending keeps its independent reads.
pub fn latest(db: &Store, state: &State, dsp: &str, id: &str) -> Result<GroupMessages> {
    page(db, state, dsp, id, None, true)
}

fn page(
    db: &Store,
    state: &State,
    dsp: &str,
    id: &str,
    before: Option<(i64, &str)>,
    reuse: bool,
) -> Result<GroupMessages> {
    let kept = db
        .communications_group(dsp, id)?
        .ok_or_else(|| Error::new("communications_group_not_found", 404))?;
    let people = People::read(db, state, dsp)?;
    let (sent, answers) = db.communications_group_entries(dsp, id, before, PAGE + 1)?;
    let mut history = entries(db, &people, dsp, sent, answers)?;
    let more = history.len() > PAGE;
    if more {
        history.remove(0);
    }
    let details = if reuse { history.as_slice() } else { &[] };
    let group = summaries(db, &people, dsp, vec![kept], details)?.remove(0);
    Ok(GroupMessages {
        group,
        entries: history.into_iter().map(|(_, _, entry)| entry).collect(),
        more,
        limits: SLACK.into(),
    })
}

/// Who the group `id` went to, who first sent it and when, and where it stands with each: those
/// who answered first, the first to first, then the rest by name.
pub fn people(db: &Store, state: &State, dsp: &str, id: &str) -> Result<GroupPeople> {
    let messages = db.communications_group_messages(dsp, id)?;
    let (Some(first), Some(latest)) = (messages.first(), messages.last()) else {
        return Err(Error::new("communications_group_not_found", 404));
    };
    let people = People::read(db, state, dsp)?;
    let answered: HashMap<(String, String), i64> = db
        .communications_group_answered(dsp, id)?
        .into_iter()
        .map(|(team, user, at)| ((team, user), at))
        .collect();
    let gone: HashMap<(String, String), Delivery> = db
        .communications_deliveries(dsp, &latest.id)?
        .into_iter()
        .map(|delivery| ((delivery.team.clone(), delivery.user.clone()), delivery))
        .collect();
    let members = db.communications_group_people(dsp, id)?;
    let mut teams: Vec<&str> = members.iter().map(|member| member.team.as_str()).collect();
    teams.sort_unstable();
    teams.dedup();
    let mut conversations: HashMap<(String, String), String> = HashMap::new();
    for team in teams {
        for conversation in db.communications_in(dsp, team)? {
            conversations.insert((conversation.team, conversation.user), conversation.id);
        }
    }
    let mut listed: Vec<(Option<i64>, GroupPerson)> = members
        .into_iter()
        .map(|member| {
            let key = (member.team.clone(), member.user.clone());
            let replied = answered.get(&key).copied();
            let (state, not_sent) = match (replied, gone.get(&key)) {
                (Some(_), _) => (GroupPersonState::Replied, None),
                (
                    None,
                    Some(Delivery {
                        status: DeliveryStatus::Sent,
                        ..
                    }),
                ) => (GroupPersonState::Sent, None),
                (
                    None,
                    Some(Delivery {
                        status: DeliveryStatus::Failed,
                        reason,
                        ..
                    }),
                ) => (
                    GroupPersonState::NotSent,
                    Some(NotSent::of(reason.as_deref())),
                ),
                (None, _) => (GroupPersonState::Sending, None),
            };
            let person = GroupPerson {
                person: people.correspondent(&member.team, &member.user, &member.name),
                conversation_id: conversations.remove(&key),
                team_id: member.team,
                state,
                not_sent,
            };
            (replied, person)
        })
        .collect();
    listed.sort_by(|a, b| match (a.0, b.0) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => names::compare(&a.1.person.name, &b.1.person.name),
    });
    Ok(GroupPeople {
        sent_by: first.sender_name.clone(),
        sent_at: first.at,
        people: listed.into_iter().map(|(_, person)| person).collect(),
    })
}

/// Marks done every conversation listed under the group `id` that waits, as the member `by`,
/// covering only what they were shown: what was written up to `seen`, the latest of its messages
/// and answers shown, when it was written and its ID, else everything. The group, as the list reads
/// it.
pub fn done(
    db: &Store,
    state: &State,
    dsp: &str,
    id: &str,
    by: &str,
    seen: Option<(i64, &str)>,
) -> Result<Group> {
    db.communications_group(dsp, id)?
        .ok_or_else(|| Error::new("communications_group_not_found", 404))?;
    if db.mark_communications_group_done(dsp, id, by, seen)? > 0 {
        super::live::changed(state, dsp);
    }
    one(db, state, dsp, id)
}

#[cfg(test)]
#[path = "../../tests/backend/groups.rs"]
mod tests;
