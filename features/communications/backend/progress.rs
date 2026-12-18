//! Estimate the remaining work once per History read. Include traffic ahead of this
//! automation, with independent phones and Slack workspaces progressing in parallel.
use super::{
    automated,
    groups::send,
    pace::{Pace, parts},
};
use dispatch_communications_contract::Progress;
use dispatch_core::{
    Result,
    db::{Store, now},
};
use std::collections::HashMap;

pub(super) fn progress(
    db: &Store,
    dsp: &str,
    automation: &str,
) -> Result<HashMap<String, Progress>> {
    let at = now();
    let lease = db.dsp(dsp)?;
    let mut result = HashMap::new();
    let mut phones = HashMap::new();
    for (device, key, body, ours) in lease.query_as::<(String, String, String, i64)>(
        "SELECT device,key,body,automation=?1 FROM communications_automated_texts \
         WHERE text_id IS NULL AND failed IS NULL AND pending_audit IS NULL \
         AND device IN (SELECT device FROM communications_automated_texts WHERE automation=?1 \
         AND text_id IS NULL AND failed IS NULL) ORDER BY device,asked_at,key",
        [automation],
    )? {
        let (pace, offline) = match phones.entry(device.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert((
                Pace::read(db, dsp, &device, at)?,
                automated::unready(db, dsp, &device, at)?.is_some(),
            )),
        };
        let slot = pace.slot(at, parts(&body));
        if ours == 1 {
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
    // Include the message already handed to a phone, even if it's the last in its run.
    for (key, device) in lease.query_as::<(String,String)>(
        "SELECT a.key,a.device FROM communications_automated_texts a JOIN phones_texts t ON t.id=a.text_id \
         WHERE a.automation=? AND t.status='waiting'",
        [automation],
    )? {
        result.insert(key, Progress {
            offline: automated::unready(db,dsp,&device,at)?.is_some(),
            ..Progress::default()
        });
    }
    let mut teams = HashMap::new();
    for (team, key, due) in lease.query_as::<(String,Option<String>,i64)>(
        "SELECT team_id,CASE WHEN automation=?1 THEN key END AS own,due_at FROM communications_automated_chat \
         WHERE delivered_id IS NULL AND failed IS NULL AND pending_audit IS NULL \
         UNION ALL SELECT team_id,NULL,due_at FROM communications_deliveries WHERE status='waiting' \
         ORDER BY due_at",
        [automation],
    )? {
        let (next, paused) = teams.entry(team.clone()).or_insert_with(|| {
            let until = send::cooldown_until(dsp, &team).unwrap_or(at);
            (until.max(at), until > at)
        });
        *next = due.max(*next);
        if let Some(key) = key {
            result.insert(key, Progress {
                seconds: (*next - at + 999) / 1000,
                slowed: *paused || due > at,
                offline: false,
            });
        }
        *next += 2_000;
    }
    Ok(result)
}
