//! The texts automations send: each kept as it's asked for (`communications_automated_texts`),
//! once for its key, then handed to the connected phone it was asked from by the minute's upkeep,
//! the earliest asked first and no faster than a phone sends, where it becomes a text like any
//! other (`phones_texts`), under its automation's name. One its phone hadn't taken by its `until`
//! fails, as does one whose phone was removed; none goes from another phone.
use super::{
    audited,
    pace::{GAP, PARTS, Pace},
    private,
};
use crate::backend::{
    lines,
    phone::{
        self,
        model::{By, Outgoing, PHONE_OFFLINE, PHONE_REMOVED, identifier},
        numbers::normal,
        outbox,
        storage::{Device, DeviceStore},
    },
    storage::DOMAIN,
    texts::filing,
};
use dispatch_communications_contract::{
    Asked, LONGEST_WAIT_MS, MOST_BODY, MOST_NAME, Outcome, Phone, Unready,
};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    db::{Db, FromRow, Row, Store, migrations::add_column, now},
    ensure,
    foundation::observability,
    manifest::{Maintenance, Upkeep},
};
use rusqlite::params;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

/// Handing what's due to the phones, every minute.
pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: pass,
};
/// Why a text its phone hadn't taken by its `until` failed, while that phone was online.
const TOO_LATE: &str = "too_late";
/// What a text still to hand to a phone matches in `communications_automated_texts`: one held
/// for its audit doesn't.
pub(super) const WAITING: &str = "text_id IS NULL AND (failed IS NULL OR failed='private_delivery_required') AND pending_audit IS NULL";

/// Communications' migration 28: the automation a text was sent for, if any, by the ID its
/// feature gave it (`phones_texts.automation`), and each text an automation asked for, by its
/// key: the phone it goes from (`device`), what it says and to whom, the latest it may be handed to a phone (`until`), the text it
/// became once handed (`text_id`), or why it never was (`failed`). Each step is taken only if
/// it wasn't.
pub(crate) fn add_automated(db: &Db) -> Result<()> {
    add_column(db, "phones_texts", "automation", "TEXT")?;
    db.exec(
        "CREATE TABLE IF NOT EXISTS communications_automated_texts (\
         automation TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL, \
         device TEXT NOT NULL, number TEXT NOT NULL, body TEXT NOT NULL, asked_at INTEGER NOT NULL, \
         until INTEGER NOT NULL, text_id TEXT, failed TEXT, PRIMARY KEY (automation, key)) \
         WITHOUT ROWID",
        [],
    )?;
    db.exec(
        "CREATE INDEX IF NOT EXISTS communications_automated_texts_due \
         ON communications_automated_texts (device, asked_at, key) \
         WHERE text_id IS NULL AND failed IS NULL",
        [],
    )?;
    Ok(())
}

/// A text asked for, still to hand to a phone.
struct Due {
    key: String,
    automation: String,
    name: String,
    number: String,
    body: String,
}
impl FromRow for Due {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            key: row.get("key")?,
            automation: row.get("automation")?,
            name: row.get("name")?,
            number: row.get("number")?,
            body: row.get("body")?,
        })
    }
}

/// The DSP's connected phones at `at`: each line's that is on, Dispatch Phone's own first.
pub(crate) fn phones(db: &Store, dsp: &str, at: i64) -> Result<Vec<Phone>> {
    let mut phones = Vec::new();
    for line in lines::On::of(db, dsp)?.each() {
        for device in db.phones_devices(dsp, line)? {
            phones.push(Phone {
                online: device.online(at),
                id: device.id,
                name: device.name,
                number: device.number,
            });
        }
    }
    Ok(phones)
}

/// A private document can only go from a line that is generally available.
pub(crate) fn shown_phones(db: &Store, c: &Context) -> Result<Vec<Phone>> {
    let shown = db.stored(&c.dsp.id)?.shown(false);
    let mut allowed = Vec::new();
    for phone in phones(db, &c.dsp.id, dispatch_core::db::now())? {
        if let Some(device) = db.phones_device(&c.dsp.id, &phone.id)?
            && shown
                .iter()
                .any(|id| id == lines::switch(device.line.as_deref()))
            && may_text(db, c, &phone.id)?
        {
            allowed.push(phone);
        }
    }
    Ok(allowed)
}

/// Why the phone `from` wouldn't take a text at `at`.
pub(crate) fn unready(db: &Store, dsp: &str, from: &str, at: i64) -> Result<Option<Unready>> {
    Ok(match db.phones_device(dsp, from)? {
        None => Some(Unready::NoPhone),
        Some(phone) if taking(db, dsp, &phone, at)? => None,
        Some(_) => Some(Unready::PhoneOffline),
    })
}
/// Whether `phone` would take a text at `at`: online, its line on.
fn taking(db: &Store, dsp: &str, phone: &Device, at: i64) -> Result<bool> {
    Ok(phone.online(at) && lines::on(db, dsp, phone.line.as_deref())?)
}

/// Whether the member `c` may write a text of their own from the phone `from`: it is connected,
/// its line on, and they hold what that line's page takes.
pub(crate) fn may_text(db: &Store, c: &Context, from: &str) -> Result<bool> {
    let dsp = &c.dsp.id;
    let Some(phone) = db.phones_device(dsp, from)? else {
        return Ok(false);
    };
    let line = phone.line.as_deref();
    Ok(lines::on(db, dsp, line)? && lines::permission(line).is_some_and(|held| c.can(held)))
}

/// What either queue takes: each of `ids`, its key, automation and destination, an identifier,
/// a name and body within their limits, and an `until` within a day of `at`. Answers with the
/// name as it's kept.
pub(super) fn checked<'a>(
    ids: &[&str],
    name: &'a str,
    body: &str,
    until: i64,
    at: i64,
) -> Result<&'a str> {
    let name = name.trim();
    ensure(
        ids.iter().all(|id| identifier(id))
            && (1..=MOST_NAME).contains(&name.chars().count())
            && !body.trim().is_empty()
            && body.chars().count() <= MOST_BODY
            && (at..=at + LONGEST_WAIT_MS).contains(&until),
        "invalid_input",
        400,
    )?;
    Ok(name)
}

/// Keeps `text` to be sent, asked for at `at`, unless its key was asked before.
pub(crate) fn ask(db: &Store, dsp: &str, text: &Asked<'_>, at: i64) -> Result<bool> {
    insert(db, dsp, text, at, None)
}

pub(super) fn insert(
    db: &Store,
    dsp: &str,
    text: &Asked<'_>,
    at: i64,
    pending: Option<&str>,
) -> Result<bool> {
    let ids = [text.key, text.automation, text.from];
    let name = checked(&ids, text.name, text.body, text.until, at)?;
    let number = normal(text.to).ok_or_else(|| Error::new("invalid_input", 400))?;
    let (body, hold) = private::queued(db, dsp, text.automation, text.key, text.body, pending)?;
    let inserted = db.dsp(dsp)?.exec(
        "INSERT INTO communications_automated_texts \
         (key,automation,name,device,number,body,asked_at,until,pending_audit,failed) VALUES (?,?,?,?,?,?,?,?,?,?) \
         ON CONFLICT(automation,key) DO NOTHING",
        params![
            text.key,
            text.automation,
            name,
            text.from,
            number,
            body,
            at,
            text.until,
            pending,
            hold
        ],
    )?;
    Ok(inserted == 1)
}

/// How each of `keys` the automation `automation` asked for went, in their order.
pub(crate) fn outcomes(
    db: &Store,
    dsp: &str,
    automation: &str,
    keys: &[String],
) -> Result<Vec<(String, Outcome)>> {
    let db = db.dsp(dsp)?;
    let found = db.query_as::<(String, Option<String>, Option<String>, Option<String>)>(
        "SELECT a.key,CASE WHEN a.pending_audit IS NULL THEN NULLIF(a.failed,'private_delivery_required') END,\
           CASE WHEN t.id IS NOT NULL THEN COALESCE(t.status,'waiting') END,t.error FROM communications_automated_texts a \
         LEFT JOIN phones_texts t ON t.id=a.text_id \
         WHERE a.automation=?1 AND a.key IN (SELECT value FROM json_each(?2))",
        params![automation, serde_json::to_string(keys)?],
    )?;
    let went: BTreeMap<String, Outcome> = found
        .into_iter()
        .map(|(key, failed, status, error)| {
            let outcome = match (failed, status.as_deref()) {
                (Some(why), _) => Outcome::Failed(why),
                (None, None) => Outcome::Waiting,
                (None, Some("sent")) => Outcome::Sent,
                (None, Some("delivered")) => Outcome::Delivered,
                (None, Some("failed")) => Outcome::Failed(error.unwrap_or_default()),
                (None, Some(_)) => Outcome::Sending,
            };
            (key, outcome)
        })
        .collect();
    Ok(keys
        .iter()
        .filter_map(|key| Some((key.clone(), went.get(key)?.clone())))
        .collect())
}

/// Check capacity before taking a write turn. Recheck inside the filing transaction,
/// since a reply, a phone report or a disconnect can race the read.
fn available(db: &Store, dsp: &str, id: &str, needs: usize, at: i64) -> Result<bool> {
    let mut pace = Pace::read(db, dsp, id, at)?;
    Ok(!pace.pending && pace.slot(at, needs) <= at)
}

#[derive(Default)]
struct Work {
    write: bool,
    online: bool,
}

fn work(db: &Store, dsp: &str, at: i64) -> Result<Work> {
    let lease = db.dsp(dsp)?;
    let mut work = Work::default();
    for (id, until) in lease.query_as::<(String, i64)>(
        &format!(
            "SELECT device, min(until) FROM communications_automated_texts \
             WHERE {WAITING} GROUP BY device"
        ),
        [],
    )? {
        let Some(phone) = db.phones_device(dsp, &id)? else {
            work.write = true;
            continue;
        };
        work.write |= until < at;
        if taking(db, dsp, &phone, at)? {
            work.online = true;
            if !work.write
                && let Some((automation, body)) = lease.one_as::<(String, String)>(
                    &format!(
                        "SELECT automation,body FROM communications_automated_texts WHERE device=? \
                         AND {WAITING} ORDER BY asked_at,key LIMIT 1"
                    ),
                    [&id],
                )?
            {
                let needs = private::parts(&automation, &body)?;
                work.write = needs > PARTS || available(db, dsp, &id, needs, at)?;
            }
        }
    }
    Ok(work)
}

/// Reject oversized texts without consuming the phone's next send slot.
fn next_text(db: &Db, device: &str) -> Result<Option<(Due, usize)>> {
    while let Some(text) = db.one_as::<Due>(
        &format!(
            "SELECT key,automation,name,number,body FROM communications_automated_texts \
             WHERE device=?1 AND {WAITING} ORDER BY asked_at,key LIMIT 1"
        ),
        [device],
    )? {
        let needs = private::parts(&text.automation, &text.body)?;
        if needs <= PARTS {
            return Ok(Some((text, needs)));
        }
        db.exec(
            "UPDATE communications_automated_texts SET failed='sms_too_long' \
                 WHERE automation=? AND key=?",
            params![text.automation, text.key],
        )?;
    }
    Ok(None)
}

/// Hand at most one request to each available phone, oldest first. Expire even
/// the requests behind a stalled phone or a long cooldown.
fn hand(db: &Store, dsp: &str, at: i64) -> Result<(BTreeSet<String>, Vec<String>)> {
    let lease = db.dsp(dsp)?;
    let waiting = lease.query_as::<(String,)>(
        &format!(
            "SELECT DISTINCT device FROM communications_automated_texts \
             WHERE {WAITING} ORDER BY device"
        ),
        [],
    )?;
    let (mut phones, mut texts) = (BTreeSet::new(), Vec::new());
    for (id,) in waiting {
        let Some(phone) = db.phones_device(dsp, &id)? else {
            lease.exec(
                &format!(
                    "UPDATE communications_automated_texts SET failed=?1 \
                     WHERE device=?2 AND {WAITING}"
                ),
                params![PHONE_REMOVED, id],
            )?;
            continue;
        };
        let taking = taking(db, dsp, &phone, at)?;
        lease.exec(
            &format!(
                "UPDATE communications_automated_texts SET failed=?1 \
                 WHERE device=?2 AND {WAITING} AND until<?3"
            ),
            params![if taking { TOO_LATE } else { PHONE_OFFLINE }, id, at],
        )?;
        if !taking {
            continue;
        }
        let Some((text, needs)) = next_text(&lease, &id)? else {
            continue;
        };
        if available(db, dsp, &id, needs, at)? {
            let automation = text.automation.clone();
            let outgoing = Outgoing {
                to: text.number,
                body: if automation == dispatch_communications_contract::PRIVATE_DOCUMENT {
                    private::PLACEHOLDER.to_owned()
                } else {
                    text.body
                },
                files: Vec::new(),
                gif: None,
                by: By::Automation {
                    id: text.automation,
                    name: text.name,
                    phone: id.clone(),
                },
                line: phone.line.clone(),
            };
            let sent = outbox::send(db, dsp, &outgoing, at)?;
            lease.exec(
                "UPDATE communications_automated_texts SET text_id=?,failed=NULL \
                 WHERE automation=? AND key=?",
                params![sent.id, automation, text.key],
            )?;
            texts.push(sent.id);
            phones.insert(id);
        }
    }
    Ok((phones, texts))
}

// Upkeep already runs once per minute. A tick just under 60 seconds after
// the previous one still needs to service the queue.
fn pass(state: Arc<State>, _: bool) -> Upkeep {
    Box::pin(async move {
        let failed = |dsp: Option<&str>, error: &Error| {
            observability::event(
                "error",
                "communications_automated_failed",
                json!({"dspId":dsp,"error":error.code}),
            );
        };
        let dsps = state.read(|db| lines::serving(db, db.served_ids()?)).await;
        let dsps = match dsps {
            Ok(dsps) => dsps,
            Err(error) => return failed(None, &error),
        };
        // Supervised by upkeep. Only keep probing DSPs with active phones. Spread
        // the initial scans and finish before the next minute's pass.
        let start = tokio::time::Instant::now();
        let mut active = tokio::task::JoinSet::new();
        for (index, dsp) in dsps.into_iter().enumerate() {
            let state = state.clone();
            active.spawn(async move {
                let mut next = start + Duration::from_millis((index as u64 * 137) % 3000);
                loop {
                    tokio::time::sleep_until(next).await;
                    match handing(&state, &dsp, now()).await {
                        Ok(true) => (),
                        Ok(false) => break,
                        Err(error) => return failed(Some(&dsp), &error),
                    }
                    next = tokio::time::Instant::now() + Duration::from_millis(GAP as u64);
                    if next >= start + Duration::from_secs(59) {
                        break;
                    }
                }
            });
        }
        active.join_all().await;
    })
}

/// Hands what's due of the DSP's at `at`, and wakes each phone handed one. With none waiting
/// it only reads: most minutes have none.
pub(crate) async fn handing(state: &Arc<State>, dsp: &str, at: i64) -> Result<bool> {
    let of = dsp.to_owned();
    let (ready, held) = state
        .read(move |db| Ok((work(db, &of, at)?, audited::pending(db, &of)?)))
        .await?;
    let recovery = if held {
        let of = dsp.to_owned();
        state
            .run_serving(dsp, DOMAIN, move |db| audited::recover(db, &of))
            .await
    } else {
        Ok(())
    };
    // Recovery errors are reported after handing unrelated ready messages.
    if !ready.write && (!held || recovery.is_err()) {
        return recovery.map(|()| ready.online);
    }
    let of = dsp.to_owned();
    let phones = filing::changing(state, dsp, move |db| hand(db, &of, at.max(now()))).await?;
    for phone in &phones {
        phone::live::queued_for(state, dsp, Some(phone));
    }
    recovery.map(|()| ready.online || !phones.is_empty())
}

#[cfg(test)]
#[path = "../../tests/backend/automation/sms.rs"]
mod tests;
