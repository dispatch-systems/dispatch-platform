//! What's broken, for the platform owners alone: the server's own failed answers, storage running
//! low and its own data's backup failing, and at each active DSP what core and its features find
//! wrong now. Looked at once a minute and kept in the
//! platform's database, which the DSPs page and Diagnostics read, and emailed to the owners once,
//! as the next look still finds it. One that ends is kept 12 hours more: back sooner, it's listed
//! again and not emailed again.
use crate::{
    Changes, Error, Result, State,
    accounts::api::types::Dsp,
    backups::history,
    collection::troubles::{self as collecting, COLLECTION},
    db::{FromRow, Row, Store, at, objects::PLATFORM},
    foundation::{clock, observability},
    manifest::{Trouble, registry},
    platform_owner::api::types::PlatformTrouble,
    server::mail::templates,
};
use rusqlite::params;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// The kind of email the owners' notice is, as the mail log names it.
pub(crate) const NOTICE: &str = "trouble";
/// How long one that ended is kept, and not emailed again if it comes back.
const KEPT_MS: i64 = 12 * 60 * 60 * 1000;
/// The most lines of an email: one takes 1.6 KB at most, its DSP's name 100 characters escaped, so
/// it always fits in what the mail Worker reads (`mail::MESSAGE_MOST_BYTES`).
const LINES_MOST: usize = 40;
/// What the server's own is said of, where another names its DSP.
const SERVER: &str = "Dispatch";
const GIB: u64 = 1 << 30;
/// The least storage left free: about what a release's copy and a week of growth take, so there's
/// time to act before the disk is full.
const STORAGE_LEAST: u64 = 15 * GIB;

/// What a look found: of a DSP, by its ID, or of the server itself.
type Found = (Option<String>, Vec<Trouble>);

/// One as kept.
struct Kept {
    id: String,
    dsp: Option<String>,
    words: String,
    ended_at: Option<i64>,
    emailed_at: Option<i64>,
}
impl FromRow for Kept {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            dsp: row.get("dsp_id")?,
            words: row.get("words")?,
            ended_at: row.get("ended_at")?,
            emailed_at: row.get("emailed_at")?,
        })
    }
}

/// What a look changes of what's kept.
enum Change {
    /// It began, or came back, emailed already or not.
    Began {
        id: String,
        dsp: Option<String>,
        words: String,
        emailed_at: Option<i64>,
    },
    Reworded {
        id: String,
        words: String,
    },
    Ended(String),
    /// It ended long enough ago.
    LetGo(String),
}

/// One that's broken now, as the owners read it.
struct Open {
    id: String,
    dsp: Option<String>,
    /// The DSP's name, or the server's own.
    name: String,
    timezone: Option<String>,
    words: String,
    began_at: i64,
    emailed_at: Option<i64>,
}
impl FromRow for Open {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let name: Option<String> = row.get("name")?;
        Ok(Self {
            id: row.get("id")?,
            dsp: row.get("dsp_id")?,
            name: name.unwrap_or_else(|| SERVER.to_owned()),
            timezone: row.get("timezone")?,
            words: row.get("words")?,
            began_at: row.get("began_at")?,
            emailed_at: row.get("emailed_at")?,
        })
    }
}
impl Open {
    fn named(&self) -> String {
        format!("{}: {}", self.name, self.words)
    }
    /// A line of the email: a DSP's says when it began, where the DSP is, as "Dec 25, 7:02 AM
    /// CST". The server's own words say when themselves.
    fn line(&self) -> Result<String> {
        let named = self.named();
        let Some(timezone) = &self.timezone else {
            return Ok(named);
        };
        let began = jiff::Timestamp::from_millisecond(self.began_at)
            .map_err(|_| Error::new("operation_failed", 500))?;
        let began = jiff::ZonedDateTime::new(began, clock::zone(timezone)?);
        Ok(format!(
            "{named} · {}",
            began.strftime("%b %-d, %-I:%M %p %Z")
        ))
    }
}

/// Looks at what's broken at `now`, with `free` bytes of storage left, a DSP at a time so other
/// work goes between, keeps what changed since the last look and emails the owners what they
/// haven't been told of.
pub async fn look(state: &Arc<State>, now: i64, free: Result<u64>) -> Result<()> {
    let faults = state.faults.recent(now);
    let own = state.read(move |db| server(db, faults, free?)).await;
    let mut looked = vec![(None, own)];
    for dsp in state.read(|db| db.served_dsps()).await? {
        let id = dsp.id.clone();
        let troubles = state.read(move |db| broken(db, &dsp, now)).await;
        looked.push((Some(id), troubles));
    }
    let mut found: Vec<Found> = Vec::new();
    for (of, troubles) in looked {
        match troubles {
            Ok(troubles) => found.push((of, troubles)),
            // What's kept of it stays as it was at the last look.
            Err(error) => observability::event(
                "error",
                "troubles.unread",
                json!({"dspId":of,"error":error.code}),
            ),
        }
    }
    let (found, moved) = state
        .read(move |db| {
            let moved = !db.trouble_changes(&found, now)?.is_empty()
                || !db.unsent_troubles(&found, now)?.is_empty();
            Ok((found, moved))
        })
        .await?;
    if moved {
        state
            .write(Changes::Nothing, move |db| db.keep_troubles(&found, now))
            .await?;
    }
    Ok(())
}

/// The server's own: the requests it failed in the last hour, storage running low, and the backup
/// of its own data failing.
fn server(db: &Store, faults: usize, free: u64) -> Result<Vec<Trouble>> {
    let mut found = Vec::new();
    let mut add = |id: &str, words: String| {
        found.push(Trouble {
            id: id.into(),
            words,
        })
    };
    match faults {
        0 => {}
        1 => add("server", "1 server error in the last hour".into()),
        _ => add("server", format!("{faults} server errors in the last hour")),
    }
    if free < STORAGE_LEAST {
        let left = free as f64 / GIB as f64;
        add(
            "storage",
            format!("Only {left:.1} GiB of storage is available"),
        );
    }
    if db.config.backups.is_some() && history::failing(&db.platform, PLATFORM)? {
        add("backup", "The backup of its own data failed".into());
    }
    Ok(found)
}
/// What core finds broken at the DSP, then each of its features, by IDs of the DSP's own.
fn broken(db: &Store, dsp: &Dsp, now: i64) -> Result<Vec<Trouble>> {
    let listed = db.listed_troubles(&dsp.id)?;
    let on = db.features(&dsp.id)?;
    let mut found = collecting::troubles(db, dsp, &on, &listed, now)?;
    for (feature, troubles) in registry().troubles() {
        if on.iter().any(|name| name == feature.switch.id) {
            found.extend(troubles(db, dsp, now)?.into_iter().map(|trouble| Trouble {
                id: format!("{}:{}", feature.name, trouble.id),
                ..trouble
            }));
        }
    }
    for trouble in &mut found {
        trouble.id = format!("{}:{}", dsp.id, trouble.id);
    }
    Ok(found)
}

impl Store {
    /// What the last look left listed of the DSP, by IDs of the DSP's own.
    fn listed_troubles(&self, dsp: &str) -> Result<HashSet<String>> {
        let listed: Vec<(String,)> = self.platform.query_as(
            "SELECT substr(id,length(dsp_id)+2) FROM troubles \
             WHERE dsp_id=? AND ended_at IS NULL",
            [dsp],
        )?;
        Ok(listed.into_iter().map(|(id,)| id).collect())
    }
    /// What `found` changes of what's kept: nothing of one that couldn't be looked at, and all
    /// of one no longer active ends.
    fn trouble_changes(&self, found: &[Found], now: i64) -> Result<Vec<Change>> {
        let served: HashSet<String> = self.served_ids()?.into_iter().collect();
        let serves = |dsp: &Option<String>| dsp.as_ref().is_none_or(|dsp| served.contains(dsp));
        let rows: Vec<Kept> = self
            .platform
            .query_as("SELECT * FROM troubles ORDER BY id", [])?;
        let let_go = |kept: &Kept| kept.ended_at.is_some_and(|ended| now - ended >= KEPT_MS);
        let kept: HashMap<&str, &Kept> = rows
            .iter()
            .filter(|kept| !let_go(kept))
            .map(|kept| (kept.id.as_str(), kept))
            .collect();
        let mut changes = Vec::new();
        let mut broken = HashSet::new();
        for (dsp, troubles) in found.iter().filter(|(dsp, _)| serves(dsp)) {
            for Trouble { id, words } in troubles {
                broken.insert(id.as_str());
                match kept.get(id.as_str()) {
                    Some(kept) if kept.ended_at.is_none() && kept.words == *words => {}
                    Some(kept) if kept.ended_at.is_none() => changes.push(Change::Reworded {
                        id: id.clone(),
                        words: words.clone(),
                    }),
                    before => changes.push(Change::Began {
                        id: id.clone(),
                        dsp: dsp.clone(),
                        words: words.clone(),
                        emailed_at: before.and_then(|kept| kept.emailed_at),
                    }),
                }
            }
        }
        let looked: HashSet<&Option<String>> = found.iter().map(|(dsp, _)| dsp).collect();
        for kept in rows
            .iter()
            .filter(|kept| !broken.contains(kept.id.as_str()))
        {
            if let_go(kept) {
                changes.push(Change::LetGo(kept.id.clone()));
            } else if kept.ended_at.is_none() && (looked.contains(&kept.dsp) || !serves(&kept.dsp))
            {
                changes.push(Change::Ended(kept.id.clone()));
            }
        }
        Ok(changes)
    }
    /// Keeps what a look found, and emails the owners what they haven't been told of.
    fn keep_troubles(&self, found: &[Found], now: i64) -> Result<()> {
        self.platform.transaction(|| {
            for change in self.trouble_changes(found, now)? {
                match change {
                    Change::Began {
                        id,
                        dsp,
                        words,
                        emailed_at,
                    } => self.platform.exec(
                        "INSERT OR REPLACE INTO troubles(id,dsp_id,words,began_at,emailed_at) \
                         VALUES (?,?,?,?,?)",
                        params![id, dsp, words, now, emailed_at],
                    )?,
                    Change::Reworded { id, words } => self
                        .platform
                        .exec("UPDATE troubles SET words=? WHERE id=?", [words, id])?,
                    Change::Ended(id) => self.platform.exec(
                        "UPDATE troubles SET ended_at=? WHERE id=?",
                        params![now, id],
                    )?,
                    Change::LetGo(id) => self
                        .platform
                        .exec("DELETE FROM troubles WHERE id=?", [id])?,
                };
            }
            self.email_troubles(found, now)
        })
    }
    /// What's broken now, the server's own first, then each DSP's by its name.
    fn open_troubles(&self) -> Result<Vec<Open>> {
        self.platform.query_as(
            "SELECT t.*,d.name,d.timezone FROM troubles t LEFT JOIN dsps d ON d.id=t.dsp_id \
             WHERE t.ended_at IS NULL ORDER BY t.dsp_id IS NOT NULL,d.name COLLATE NOCASE,t.id",
            [],
        )
    }
    /// What of `found` is still to be emailed at `now`, email being on: only what an earlier look
    /// found too, as what was just switched on, or put right, may take a moment to work.
    fn unsent_troubles(&self, found: &[Found], now: i64) -> Result<Vec<Open>> {
        if !self.config.mail_available() {
            return Ok(vec![]);
        }
        let found: HashSet<&str> = found
            .iter()
            .flat_map(|(_, troubles)| troubles)
            .map(|trouble| trouble.id.as_str())
            .collect();
        if found.is_empty() {
            return Ok(vec![]);
        }
        let mut unsent = self.open_troubles()?;
        unsent.retain(|one| {
            one.emailed_at.is_none() && one.began_at < now && found.contains(one.id.as_str())
        });
        Ok(unsent)
    }
    /// Emails the owners what's still to be, in one notice of as many as it holds: the rest go in
    /// the next look's.
    fn email_troubles(&self, found: &[Found], now: i64) -> Result<()> {
        let mut unsent = self.unsent_troubles(found, now)?;
        unsent.truncate(LINES_MOST);
        let Some(first) = unsent.first() else {
            return Ok(());
        };
        let subject = match unsent.len() {
            1 => first.named(),
            several => format!("{several} problems on Dispatch"),
        };
        let lines = unsent.iter().map(Open::line).collect::<Result<Vec<_>>>()?;
        let config = &self.config;
        let paragraphs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let url = format!("{}/#jobs", config.origin);
        let queued = self.notify_platform_owners(NOTICE, |_| {
            templates::notice(&templates::Notice {
                origin: &config.origin,
                dev: config.environment.is_preview(),
                subject: &subject,
                preheader: &first.named(),
                heading: &subject,
                paragraphs: &paragraphs,
                action: Some(("Open Diagnostics", &url)),
                note: "",
                footer: "You're getting this because you're a platform owner of Dispatch.",
            })
        });
        if !queued.is_empty() {
            let told: Vec<&str> = unsent.iter().map(|one| one.id.as_str()).collect();
            self.platform.exec(
                "UPDATE troubles SET emailed_at=? WHERE id IN (SELECT value FROM json_each(?))",
                params![now, serde_json::to_string(&told)?],
            )?;
        }
        Ok(())
    }
    /// What's broken now, for the platform owners' pages.
    pub(crate) fn platform_troubles(&self) -> Result<Vec<PlatformTrouble>> {
        let open = self.open_troubles()?.into_iter();
        Ok(open
            .map(|one| PlatformTrouble {
                collection: one
                    .dsp
                    .as_ref()
                    .is_some_and(|dsp| one.id.starts_with(&format!("{dsp}:{COLLECTION}"))),
                id: one.id,
                dsp_id: one.dsp,
                name: one.name,
                words: one.words,
                began_at: at(one.began_at),
            })
            .collect())
    }
}

#[cfg(test)]
#[path = "../tests/backend/troubles.rs"]
mod tests;
