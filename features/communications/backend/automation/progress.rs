//! Estimate the remaining work once per History read. Include traffic ahead of this
//! automation, with independent phones and Slack workspaces progressing in parallel.
use super::{
    chat,
    pace::{PARTS, Pace},
    private, sms,
};
use crate::backend::slack::post::{OPEN, POST};
use dispatch_communications_contract::Progress;
use dispatch_core::{
    Result,
    db::{Store, now},
};
use dispatch_slack::kit::Bot;
use rusqlite::params;
use std::collections::HashMap;

pub(super) fn progress(
    db: &Store,
    dsp: &str,
    automation: &str,
    keys: &[&str],
) -> Result<HashMap<String, Progress>> {
    let at = now();
    let lease = db.dsp(dsp)?;
    let mut result = HashMap::new();
    let mut phones = HashMap::new();
    for (device, key, body, sender) in lease.query_as::<(String, String, String, String)>(
        &format!(
            "SELECT device,key,body,automation FROM communications_automated_texts \
             WHERE {waiting} \
             AND device IN (SELECT device FROM communications_automated_texts WHERE automation=?1 \
             AND {waiting}) ORDER BY device,asked_at,key",
            waiting = sms::WAITING
        ),
        [automation],
    )? {
        let (pace, offline) = match phones.entry(device.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert((
                Pace::read(db, dsp, &device, at)?,
                sms::unready(db, dsp, &device, at)?.is_some(),
            )),
        };
        let needs = private::parts(&sender, &body)?;
        if needs > PARTS {
            continue;
        }
        let slot = pace.slot(at, needs);
        if sender == automation {
            result.insert(
                key,
                Progress {
                    seconds: (slot - at + 999) / 1000,
                    offline: *offline,
                    slowed: pace.paused_until > at,
                },
            );
        }
    }
    // Include the message already handed to a phone, even if it's the last in its run. Looked for
    // among `keys` alone: an automation keeps every text it ever sent.
    for (key, device) in lease.query_as::<(String,String)>(
        "SELECT a.key,a.device FROM communications_automated_texts a JOIN phones_texts t ON t.id=a.text_id \
         WHERE a.automation=?1 AND a.key IN (SELECT value FROM json_each(?2)) AND (t.status='waiting' OR t.status IS NULL)",
        params![automation, serde_json::to_string(keys)?],
    )? {
        result.insert(key, Progress {
            offline: sms::unready(db,dsp,&device,at)?.is_some(),
            ..Progress::default()
        });
    }
    // Only DMs without an existing channel require conversations.open. A long
    // wait on that method must not push a ready post past its own deadline.
    let mut limits = HashMap::new();
    let mut queued = Vec::new();
    for (team, key, due, unopened) in lease.query_as::<(String,Option<String>,i64,bool)>(
        &format!(
            "SELECT q.team_id,q.own,q.due_at,c.id IS NULL FROM (\
             SELECT team_id,user_id,CASE WHEN automation=?1 THEN key END AS own,due_at FROM communications_automated_chat \
             WHERE {} \
             UNION ALL SELECT team_id,user_id,NULL,due_at FROM communications_deliveries WHERE status='waiting') q \
             LEFT JOIN communications_conversations c ON c.team_id=q.team_id AND c.user_id=q.user_id \
             ORDER BY q.due_at",
            chat::WAITING
        ),
        [automation],
    )? {
        let (post, open) = *limits.entry(team.clone()).or_insert_with(|| {
            (Bot::cooldown_until(dsp,&team,POST).unwrap_or(at),
                Bot::cooldown_until(dsp,&team,OPEN).unwrap_or(at))
        });
        let ready = if unopened { post.max(open) } else { post };
        queued.push((due.max(ready), team, key));
    }
    queued.sort_by_key(|(ready, _, _)| *ready);
    let mut teams = HashMap::new();
    for (ready, team, key) in queued {
        let next = teams.entry(team).or_insert(at);
        let slot = ready.max(*next);
        if let Some(key) = key {
            result.insert(
                key,
                Progress {
                    seconds: (slot - at + 999) / 1000,
                    slowed: ready > at,
                    offline: false,
                },
            );
        }
        *next = slot + 2_000;
    }
    Ok(result)
}
