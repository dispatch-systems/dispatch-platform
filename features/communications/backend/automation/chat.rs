//! Private Slack messages requested by automations. Keep the request and its outcome together,
//! separate from groups. Both use the same per-DSP sender and per-workspace pacing.
use super::{private, sms::checked};
use crate::backend::slack::{
    conversations,
    delivery::{Due, Outcome as Attempt, Post, Work},
    storage::{
        conversations::opened,
        messages::{Author, Sent, sent_out},
        settlement::settle_with,
    },
};
use crate::integrations::messages;
use dispatch_communications_contract::{ChatAsked, ChatMember, ChatWorkspace, Outcome};
use dispatch_core::{
    Result,
    db::{Db, Store, migrations::add_column, now},
    foundation::crypto,
};
use dispatch_slack::kit;
use rusqlite::params;
use std::collections::HashMap;

/// What a message still to post matches in `communications_automated_chat`: one held for its
/// audit doesn't.
pub(crate) const WAITING: &str = "delivered_id IS NULL AND (failed IS NULL OR failed='private_delivery_required') AND pending_audit IS NULL";

/// A random ID identifies the post in Slack metadata. The caller's key stays in the DSP.
pub(crate) fn migrate(db: &Db) -> Result<()> {
    add_column(db, "communications_messages", "automation", "TEXT")?;
    db.exec(
        "CREATE TABLE IF NOT EXISTS communications_automated_chat (\
         message_id TEXT PRIMARY KEY, automation TEXT NOT NULL, key TEXT NOT NULL, \
         name TEXT NOT NULL, team_id TEXT NOT NULL, user_id TEXT NOT NULL, body TEXT NOT NULL, \
         at INTEGER NOT NULL, until INTEGER NOT NULL, due_at INTEGER NOT NULL, \
         claimed_until INTEGER, posting_since INTEGER, attempts INTEGER NOT NULL DEFAULT 0, \
         delivered_id TEXT REFERENCES communications_messages(id), failed TEXT, \
         UNIQUE (automation,key))",
        [],
    )?;
    db.exec(
        "CREATE INDEX IF NOT EXISTS communications_automated_chat_due \
         ON communications_automated_chat (due_at,at,message_id) \
         WHERE delivered_id IS NULL AND failed IS NULL",
        [],
    )?;
    Ok(())
}

pub(crate) fn workspaces(db: &Store, dsp: &str) -> Result<Vec<ChatWorkspace>> {
    if !db.feature_enabled(dsp, crate::FEATURE.name)? || !db.feature_enabled(dsp, "slack")? {
        return Ok(Vec::new());
    }
    let on = kit::workspaces_on(db, dsp, messages::ID)?;
    let mut members: HashMap<String, Vec<ChatMember>> = HashMap::new();
    for (team, member) in kit::members(db, dsp)? {
        if member.active && on.contains(&team) {
            members.entry(team).or_default().push(ChatMember {
                id: member.user,
                name: member.name,
            });
        }
    }
    Ok(kit::workspaces(db, dsp)?
        .into_iter()
        .filter(messages::approved)
        .filter_map(|workspace| {
            Some(ChatWorkspace {
                members: members.remove(&workspace.team)?,
                name: conversations::named(&workspace),
                id: workspace.team,
            })
        })
        .collect())
}

/// As with phone texts, address resolution belongs to the caller. The worker checks this
/// precise account again when it can actually post.
pub(crate) fn ask(db: &Store, dsp: &str, text: &ChatAsked<'_>) -> Result<bool> {
    insert(db, dsp, text, now(), None)
}

pub(super) fn insert(
    db: &Store,
    dsp: &str,
    text: &ChatAsked<'_>,
    at: i64,
    pending: Option<&str>,
) -> Result<bool> {
    let ids = [text.key, text.automation, text.team, text.user];
    let name = checked(&ids, text.name, text.body, text.until, at)?;
    let message = crypto::id("chat")?;
    let (body, hold) = private::queued(db, dsp, text.automation, &message, text.body, pending)?;
    let inserted = db.dsp(dsp)?.exec(
        "INSERT INTO communications_automated_chat \
         (message_id,automation,key,name,team_id,user_id,body,at,until,due_at,pending_audit,failed) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?8,?10,?11) ON CONFLICT(automation,key) DO NOTHING",
        params![
            message,
            text.automation,
            text.key,
            name,
            text.team,
            text.user,
            body,
            at,
            text.until,
            pending,
            hold
        ],
    )?;
    Ok(inserted == 1)
}

pub(crate) fn outcomes(
    db: &Store,
    dsp: &str,
    automation: &str,
    keys: &[String],
) -> Result<Vec<(String, Outcome)>> {
    let rows = db
        .dsp(dsp)?
        .query_as::<(String, Option<String>, Option<String>, Option<i64>)>(
            "SELECT a.key,CASE WHEN a.pending_audit IS NULL THEN NULLIF(a.failed,'private_delivery_required') END,a.delivered_id,a.posting_since FROM json_each(?1) k \
         JOIN communications_automated_chat a ON a.automation=?2 AND a.key=k.value ORDER BY k.key",
            params![serde_json::to_string(keys)?, automation],
        )?;
    Ok(rows
        .into_iter()
        .map(|(key, failed, delivered, posting)| {
            let outcome = match (failed, delivered, posting) {
                (Some(reason), _, _) => Outcome::Failed(reason),
                (_, Some(_), _) => Outcome::Sent,
                (_, _, Some(_)) => Outcome::Sending,
                _ => Outcome::Waiting,
            };
            (key, outcome)
        })
        .collect())
}

#[derive(Clone, Debug)]
pub(crate) struct Chat {
    pub automation: String,
    pub name: String,
    pub body: String,
    pub until: i64,
}

pub(crate) fn due(db: &Store, dsp: &str, team: &str, at: i64) -> Result<Option<Due>> {
    let mut due = db.dsp(dsp)?.one_as::<Due>(
        &format!(
            "SELECT * FROM communications_automated_chat WHERE {WAITING} AND team_id=?2 \
             AND due_at<=?1 AND coalesce(claimed_until,0)<=?1 ORDER BY due_at,at,message_id LIMIT 1"
        ),
        params![at, team],
    )?;
    if let Some(item) = &mut due
        && let Work::Automated(chat) = &mut item.work
        && chat.automation == dispatch_communications_contract::PRIVATE_DOCUMENT
    {
        chat.body = private::open(db, dsp, &item.message, &chat.body)?;
    }
    Ok(due)
}

/// A crash leaves posting_since in place. The next claim searches Slack before posting again.
pub(crate) fn claim(
    db: &Store,
    dsp: &str,
    id: &str,
    at: i64,
    until: i64,
) -> Result<Option<Option<i64>>> {
    let db = db.dsp(dsp)?;
    db.transaction(|| {
        let Some((since,)) = db.one_as::<(Option<i64>,)>(
            &format!(
                "SELECT posting_since FROM communications_automated_chat WHERE message_id=?1 \
                 AND {WAITING} AND due_at<=?2 AND coalesce(claimed_until,0)<=?2"
            ),
            params![id, at],
        )? else { return Ok(None) };
        db.exec(
            "UPDATE communications_automated_chat SET claimed_until=?,posting_since=coalesce(posting_since,?) \
             WHERE message_id=?", params![until, at, id],
        )?;
        Ok(Some(since))
    })
}

impl Chat {
    /// What it posts, under its automation's name alone.
    pub(crate) fn post(&self) -> Post {
        Post {
            text: self.body.clone(),
            name: self.name.clone(),
            email: None,
            initials: None,
            photos: Vec::new(),
            uploaded: Vec::new(),
        }
    }
    pub(crate) fn finish(
        &self,
        db: &Store,
        dsp: &str,
        item: &Due,
        outcome: &Attempt,
    ) -> Result<()> {
        let db = db.dsp(dsp)?;
        match outcome {
            Attempt::Sent {
                name,
                channel,
                ts,
                at,
                ..
            } => db.transaction(|| {
                let conversation = opened(&db, &item.team, &item.user, channel, name)?;
                let sent = Sent {
                    ts,
                    text: if self.automation == dispatch_communications_contract::PRIVATE_DOCUMENT {
                        private::PLACEHOLDER
                    } else {
                        &self.body
                    },
                    at: *at,
                    by: Author::Automation(&self.automation),
                    name: &self.name,
                    photos: &[],
                    gif: None,
                };
                let (id, touched) = sent_out(&db, &conversation, &sent, None)?;
                db.exec(
                    "UPDATE communications_automated_chat SET delivered_id=?,failed=NULL,claimed_until=NULL,\
                     posting_since=NULL WHERE message_id=?",
                    params![id, item.message],
                )?;
                settle_with(&db, &conversation, touched)
            }),
            Attempt::Later {
                at,
                counted,
                unposted,
                ..
            } => {
                // Wake by the deadline to expire an unposted request. A possible post still
                // needs recovery, even after the deadline, at the normal retry interval.
                let next = if *unposted {
                    (*at).min(self.until)
                } else {
                    *at
                };
                db.exec(
                    "UPDATE communications_automated_chat SET due_at=?,claimed_until=NULL,\
                     attempts=attempts+?,posting_since=CASE WHEN ? THEN NULL ELSE posting_since END \
                     WHERE message_id=?", params![next, counted, unposted, item.message],
                )?;
                Ok(())
            }
            Attempt::Failed { reason } => {
                db.exec(
                    "UPDATE communications_automated_chat SET failed=?,claimed_until=NULL \
                     WHERE message_id=?",
                    params![reason, item.message],
                )?;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/backend/automation/chat.rs"]
mod tests;
