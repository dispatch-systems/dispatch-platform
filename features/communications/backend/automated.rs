//! The texts automations send: each kept as it's asked for (`communications_automated_texts`),
//! once for its key, then handed to one of Dispatch Phone's own phones by the minute's upkeep,
//! the earliest asked first and no faster than a phone sends, where it becomes a text like any
//! other (`phones_texts`), under its automation's name. One no phone took by its `until` fails.
use super::{
    lines,
    phone::{
        self,
        model::{By, Outgoing, PHONE_OFFLINE, identifier},
        numbers::normal,
        outbox,
        storage::DeviceStore,
    },
    texts::filing,
};
use dispatch_communications_contract::{
    Asked, LONGEST_WAIT_MS, MOST_BODY, MOST_NAME, Outcome, Unready,
};
use dispatch_core::{
    Error, Result, State,
    db::{Db, FromRow, Row, Store, migrations::add_column, now},
    ensure,
    foundation::observability,
    manifest::{Maintenance, Upkeep},
};
use rusqlite::params;
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

/// Handing what's due to the phones, every minute.
pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: pass,
};
/// The most message parts handed to the phones in one pass: Android sends 30 a minute before it
/// asks its owner, so a pass a minute stays under it with room for what members send.
const PARTS: usize = 20;
/// Why a text no phone took by its `until` failed, while a phone was paired and online.
const TOO_LATE: &str = "too_late";

/// Communications' migration 28: the automation a text was sent for, if any, by the ID its
/// feature gave it (`phones_texts.automation`), and each text an automation asked for, by its
/// key: what it says and to whom, the latest it may be handed to a phone (`until`), the text it
/// became once handed (`text_id`), or why it never was (`failed`). Each step is taken only if
/// it wasn't.
pub(crate) fn add_automated(db: &Db) -> Result<()> {
    add_column(db, "phones_texts", "automation", "TEXT")?;
    db.exec(
        "CREATE TABLE IF NOT EXISTS communications_automated_texts (\
         key TEXT PRIMARY KEY, automation TEXT NOT NULL, name TEXT NOT NULL, \
         number TEXT NOT NULL, body TEXT NOT NULL, asked_at INTEGER NOT NULL, \
         until INTEGER NOT NULL, text_id TEXT, failed TEXT) WITHOUT ROWID",
        [],
    )?;
    db.exec(
        "CREATE INDEX IF NOT EXISTS communications_automated_texts_due \
         ON communications_automated_texts (asked_at, key) \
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

/// Why none of Dispatch Phone's own phones would take a text at `at`.
pub(crate) fn unready(db: &Store, dsp: &str, at: i64) -> Result<Option<Unready>> {
    let phones = db.phones_devices(dsp, None)?;
    Ok(if phones.is_empty() {
        Some(Unready::NoPhone)
    } else if phones.iter().any(|phone| phone.online(at)) {
        None
    } else {
        Some(Unready::PhoneOffline)
    })
}

/// Keeps `text` to be sent, asked for at `at`, unless its key was asked before.
pub(crate) fn ask(db: &Store, dsp: &str, text: &Asked<'_>, at: i64) -> Result<()> {
    let name = text.name.trim();
    ensure(
        identifier(text.key)
            && identifier(text.automation)
            && (1..=MOST_NAME).contains(&name.chars().count())
            && !text.body.trim().is_empty()
            && text.body.chars().count() <= MOST_BODY
            && (at..=at + LONGEST_WAIT_MS).contains(&text.until),
        "invalid_input",
        400,
    )?;
    let number = normal(text.to).ok_or_else(|| Error::new("invalid_input", 400))?;
    db.dsp(dsp)?.exec(
        "INSERT INTO communications_automated_texts \
         (key,automation,name,number,body,asked_at,until) VALUES (?,?,?,?,?,?,?) \
         ON CONFLICT(key) DO NOTHING",
        params![
            text.key,
            text.automation,
            name,
            number,
            text.body,
            at,
            text.until
        ],
    )?;
    Ok(())
}

/// How each of `keys` asked for went, in their order.
pub(crate) fn outcomes(db: &Store, dsp: &str, keys: &[String]) -> Result<Vec<(String, Outcome)>> {
    let db = db.dsp(dsp)?;
    let mut went = Vec::new();
    for key in keys {
        let found = db.one_as::<(Option<String>, Option<String>, Option<String>)>(
            "SELECT a.failed,t.status,t.error FROM communications_automated_texts a \
             LEFT JOIN phones_texts t ON t.id=a.text_id WHERE a.key=?",
            [key],
        )?;
        let Some((failed, status, error)) = found else {
            continue;
        };
        let outcome = match (failed, status.as_deref()) {
            (Some(why), _) => Outcome::Failed(why),
            (None, None) => Outcome::Waiting,
            (None, Some("sent")) => Outcome::Sent,
            (None, Some("delivered")) => Outcome::Delivered,
            (None, Some("failed")) => Outcome::Failed(error.unwrap_or_default()),
            (None, Some(_)) => Outcome::Sending,
        };
        went.push((key.clone(), outcome));
    }
    Ok(went)
}

/// How many parts a phone sends `body` in: 160 characters in one, 153 in each of several, or 70
/// and 67 where a character is outside ASCII, which is counted as outside the phone's alphabet.
fn parts(body: &str) -> usize {
    let (one, each) = if body.is_ascii() {
        (160, 153)
    } else {
        (70, 67)
    };
    let length = body.chars().count();
    if length <= one {
        1
    } else {
        length.div_ceil(each)
    }
}

/// Hands the DSP's texts due at `at` to its phones, while Dispatch Phone is on there and one is
/// online: up to `PARTS` parts' worth, the earliest asked first, each filed as it's queued; and
/// fails those still waiting past their `until`, by why no phone took them. The phones to wake.
fn hand(db: &Store, dsp: &str, at: i64) -> Result<(BTreeSet<String>, Vec<String>)> {
    let nothing = (BTreeSet::new(), Vec::new());
    if !lines::on(db, dsp, None)? {
        return Ok(nothing);
    }
    let unready = unready(db, dsp, at)?;
    let lease = db.dsp(dsp)?;
    lease.exec(
        "UPDATE communications_automated_texts SET failed=?1 \
         WHERE text_id IS NULL AND failed IS NULL AND until<?2",
        params![
            match unready {
                Some(Unready::NoPhone) => "phones_none",
                Some(Unready::PhoneOffline) => PHONE_OFFLINE,
                None => TOO_LATE,
            },
            at
        ],
    )?;
    if unready.is_some() {
        return Ok(nothing);
    }
    let due = lease.query_as::<Due>(
        "SELECT key,automation,name,number,body FROM communications_automated_texts \
         WHERE text_id IS NULL AND failed IS NULL ORDER BY asked_at,key LIMIT ?",
        [PARTS as i64],
    )?;
    let (mut left, mut phones, mut texts) = (PARTS, BTreeSet::new(), Vec::new());
    for text in due {
        // One longer than a pass allows goes alone, first in its pass.
        let needs = parts(&text.body);
        if needs > left && !texts.is_empty() {
            break;
        }
        left = left.saturating_sub(needs);
        let outgoing = Outgoing {
            to: text.number,
            body: text.body,
            files: Vec::new(),
            gif: None,
            by: By::Automation {
                id: text.automation,
                name: text.name,
            },
            line: None,
        };
        let sent = outbox::send(db, dsp, &outgoing, at)?;
        lease.exec(
            "UPDATE communications_automated_texts SET text_id=? WHERE key=?",
            params![sent.id, text.key],
        )?;
        phones.insert(sent.phone);
        texts.push(sent.id);
        if left == 0 {
            break;
        }
    }
    Ok((phones, texts))
}

fn pass(state: Arc<State>, due: bool) -> Upkeep {
    Box::pin(async move {
        if !due {
            return;
        }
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
        for dsp in dsps {
            if let Err(error) = handing(&state, &dsp, now()).await {
                failed(Some(&dsp), &error);
            }
        }
    })
}

/// Hands what's due of the DSP's at `at`, and wakes each phone handed one.
pub(crate) async fn handing(state: &Arc<State>, dsp: &str, at: i64) -> Result<()> {
    let of = dsp.to_owned();
    let phones = filing::changing(state, dsp, move |db| hand(db, &of, at)).await?;
    for phone in &phones {
        phone::live::queued_for(state, dsp, Some(phone));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/backend/automated.rs"]
mod tests;
