//! Each DSP's backups as the platform keeps them: asked for, taken or not, and the files each
//! holds by what they're kept as, until each expires.
use super::{
    api::types::{Backup, BackupDay, BackupItem, DspBackups, KeepUnit},
    contents,
    listing::Listed,
    schedule::{self, Keep},
};
use crate::{
    Error, Result,
    db::{Db, FromRow, Row, Store, at, now},
    foundation::crypto,
};
use rusqlite::params;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The most of a DSP's backups its tab lists.
const LISTED: i64 = 200;
/// How long a backup taken by hand is kept.
pub const BY_HAND_DAYS: i64 = 30;

impl FromRow for Backup {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            rule_id: row.get("rule_id")?,
            status: row.get("status")?,
            created_at: at(row.get("created_at")?),
            finished_at: row.get::<Option<i64>>("finished_at")?.map(at),
            expires_at: row.get::<Option<i64>>("expires_at")?.map(at),
            size: row.get("size")?,
            error: row.get("error")?,
        })
    }
}

/// The DSP's backups as its Backups tab shows them; `configured`, whether the server has
/// somewhere to keep them.
pub fn shown(db: &Store, dsp: &str, configured: bool) -> Result<DspBackups> {
    let tz = schedule::timezone(db, dsp)?;
    let kept = schedule::schedule(&db.platform, dsp)?;
    let rules: Vec<_> = kept
        .rules
        .iter()
        .map(|rule| rule.shown(&tz, kept.enabled))
        .collect();
    let (upcoming, calendar) = if kept.enabled {
        let whens: Vec<_> = kept.rules.iter().map(|rule| rule.when.clone()).collect();
        schedule::runs(&whens, &tz, 5)
    } else {
        (vec![], vec![])
    };
    let items = contents::items(&db.dsp_folder(dsp)?)
        .into_iter()
        .map(|item| BackupItem {
            always: item.id == contents::DISPATCH,
            id: item.id,
            label: item.label,
        })
        .collect();
    Ok(DspBackups {
        configured,
        enabled: kept.enabled,
        revision: kept.revision,
        timezone: tz.iana_name().unwrap_or_default().to_owned(),
        items,
        rules,
        upcoming,
        calendar: days(calendar),
        backups: db.platform.query_as(
            "SELECT * FROM backups WHERE dsp_id=? ORDER BY created_at DESC LIMIT ?",
            params![dsp, LISTED],
        )?,
    })
}

/// The coming weeks' days as the Backups tab draws them.
pub fn days(calendar: Vec<(jiff::civil::Date, Vec<usize>)>) -> Vec<BackupDay> {
    calendar
        .into_iter()
        .map(|(date, rules)| BackupDay {
            date: date.to_string(),
            rules,
        })
        .collect()
}

/// Asks for a backup of the DSP: by the rule `rule`, or by hand by `by`, kept as `keep` says and
/// leaving out `skipped`, whatever becomes of the rule before it's taken.
pub fn ask(
    platform: &Db,
    dsp: &str,
    rule: Option<&str>,
    by: Option<&str>,
    keep: Keep,
    skipped: &[String],
) -> Result<String> {
    let id = crypto::id("bak")?;
    let asked = now();
    platform.exec(
        "INSERT INTO backups(id,dsp_id,rule_id,requested_by,status,created_at,expires_at,\
         keep_last,skipped) VALUES (?,?,?,?,'queued',?,?,?,?)",
        params![
            id,
            dsp,
            rule,
            by,
            asked,
            keep.expires(asked),
            keep.last(),
            serde_json::to_string(skipped)?
        ],
    )?;
    Ok(id)
}

/// Asks for a backup of the DSP by hand, unless one is waiting or being taken already.
pub fn ask_by_hand(platform: &Db, dsp: &str, by: &str) -> Result<()> {
    let waiting: Option<(String,)> = platform.one_as(
        "SELECT id FROM backups WHERE dsp_id=? AND status IN ('queued','running') LIMIT 1",
        [dsp],
    )?;
    if waiting.is_none() {
        ask(
            platform,
            dsp,
            None,
            Some(by),
            Keep::For(BY_HAND_DAYS, KeepUnit::Day),
            &[],
        )?;
    }
    Ok(())
}

/// A backup waiting its turn: its ID, its DSP and what it leaves out.
pub struct Waiting {
    pub id: String,
    pub dsp: String,
    pub skipped: Vec<String>,
}
impl FromRow for Waiting {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            dsp: row.get("dsp_id")?,
            skipped: serde_json::from_str(&row.get::<String>("skipped")?)?,
        })
    }
}

/// The backup that has waited longest.
pub fn next(platform: &Db) -> Result<Option<Waiting>> {
    platform.one_as(
        "SELECT id,dsp_id,skipped FROM backups WHERE status='queued' \
         ORDER BY created_at,id LIMIT 1",
        [],
    )
}

/// Notes that the backup `id` is sending `object`: what it sent is let go of once it expires,
/// however it ends.
pub fn uploading(platform: &Db, id: &str, object: &str) -> Result<()> {
    platform.exec(
        "UPDATE backups SET files=json_insert(COALESCE(files,'[]'),'$[#]',json_object('object',?)) \
         WHERE id=?",
        params![object, id],
    )?;
    Ok(())
}

pub fn started(platform: &Db, id: &str) -> Result<()> {
    platform.exec("UPDATE backups SET status='running' WHERE id=?", [id])?;
    Ok(())
}

pub fn succeeded(platform: &Db, id: &str, files: &[Value], size: i64) -> Result<()> {
    platform.exec(
        "UPDATE backups SET status='succeeded',finished_at=?,size=?,files=?,error=NULL WHERE id=?",
        params![now(), size, serde_json::to_string(files)?, id],
    )?;
    Ok(())
}

/// The backup `id` wasn't taken, for `error`: it holds what it sent, kept to be seen as long as
/// one taken by hand, whatever its rule keeps, and its rule, if it has one, runs again within the
/// hour.
pub fn failed(platform: &Db, id: &str, error: &str) -> Result<()> {
    let failed = now();
    let rule: Option<(Option<String>,)> =
        platform.one_as("SELECT rule_id FROM backups WHERE id=?", [id])?;
    platform.exec(
        "UPDATE backups SET status='failed',finished_at=?,error=?,expires_at=? WHERE id=?",
        params![
            failed,
            error,
            schedule::expires(failed, BY_HAND_DAYS, KeepUnit::Day),
            id
        ],
    )?;
    if let Some((Some(rule),)) = rule {
        schedule::retry(platform, &rule, failed)?;
    }
    Ok(())
}

/// Whether the last two backups of `dsp` that ended both failed: one that fails is tried again
/// within the hour, so the first alone may put itself right.
pub fn failing(platform: &Db, dsp: &str) -> Result<bool> {
    let last: Vec<(String,)> = platform.query_as(
        "SELECT status FROM backups WHERE dsp_id=? AND status IN ('succeeded','failed') \
         ORDER BY created_at DESC,id DESC LIMIT 2",
        [dsp],
    )?;
    Ok(last.len() == 2 && last.iter().all(|(status,)| status == "failed"))
}

/// Fails each backup the last server was taking when it stopped, as any backup fails.
pub fn interrupted(platform: &Db) -> Result<()> {
    let running: Vec<(String,)> =
        platform.query_as("SELECT id FROM backups WHERE status='running'", [])?;
    for (id,) in running {
        failed(platform, &id, "backup_interrupted")?;
    }
    Ok(())
}

/// Lets each backup kept as one of its rule's newest go by `now` once that many newer were
/// taken: as many as its rule's newest backup says, so a rule changed or removed since counts as
/// it last kept.
pub fn outnumbered(platform: &Db, now: i64) -> Result<()> {
    platform.exec(
        "UPDATE backups SET expires_at=?1 WHERE id IN (SELECT id FROM (SELECT id, \
         ROW_NUMBER() OVER newest AS place, FIRST_VALUE(keep_last) OVER newest AS kept \
         FROM backups WHERE status='succeeded' AND keep_last IS NOT NULL AND expires_at IS NULL \
         WINDOW newest AS (PARTITION BY dsp_id, rule_id ORDER BY created_at DESC, id DESC)) \
         WHERE place > kept)",
        [now],
    )?;
    Ok(())
}

/// A backup that expired: its ID and the files it held, by what they're kept as.
pub struct Expired {
    pub id: String,
    pub objects: Vec<String>,
}

/// The backups that expired by `now`, by their DSPs.
pub fn expired(platform: &Db, now: i64) -> Result<Vec<(String, Vec<Expired>)>> {
    let rows: Vec<(String, String, Option<String>)> = platform.query_as(
        "SELECT dsp_id,id,files FROM backups WHERE expires_at<=? \
         AND status IN ('succeeded','failed') ORDER BY dsp_id",
        [now],
    )?;
    let mut by_dsp: Vec<(String, Vec<Expired>)> = Vec::new();
    for (dsp, id, files) in rows {
        let expired = Expired {
            id,
            objects: objects(files.as_deref())?,
        };
        match by_dsp.last_mut() {
            Some((last, gone)) if *last == dsp => gone.push(expired),
            _ => by_dsp.push((dsp, vec![expired])),
        }
    }
    Ok(by_dsp)
}

/// Forgets the backups `ids`, once what they held is let go of.
pub fn forget(platform: &Db, ids: &[String]) -> Result<()> {
    for id in ids {
        platform.exec("DELETE FROM backups WHERE id=?", [id])?;
    }
    Ok(())
}

fn objects(files: Option<&str>) -> Result<Vec<String>> {
    let Some(files) = files else {
        return Ok(vec![]);
    };
    Ok(serde_json::from_str::<Vec<Value>>(files)?
        .iter()
        .filter_map(|file| file["object"].as_str().map(String::from))
        .collect())
}

/// The files the DSP's backups that are kept past `now` hold, by what they're kept as.
pub fn held(platform: &Db, dsp: &str, now: i64) -> Result<HashSet<String>> {
    let rows: Vec<(Option<String>,)> = platform.query_as(
        "SELECT files FROM backups WHERE dsp_id=? AND status='succeeded' \
         AND (expires_at IS NULL OR expires_at>?)",
        params![dsp, now],
    )?;
    let mut held = HashSet::new();
    for (files,) in rows {
        held.extend(objects(files.as_deref())?);
    }
    Ok(held)
}

/// How many bytes each file the DSP's backups hold holds, by what it's kept as.
pub fn sizes(platform: &Db, dsp: &str) -> Result<HashMap<String, i64>> {
    let rows: Vec<(String,)> = platform.query_as(
        "SELECT files FROM backups WHERE dsp_id=? AND status='succeeded' AND files IS NOT NULL",
        [dsp],
    )?;
    let mut sizes = HashMap::new();
    for (files,) in rows {
        for file in serde_json::from_str::<Vec<Value>>(&files)? {
            if let Some(object) = file["object"].as_str() {
                sizes.insert(object.to_owned(), file["size"].as_i64().unwrap_or(0));
            }
        }
    }
    Ok(sizes)
}

/// What the backup `id` is of, where the platform knows it.
pub fn source(platform: &Db, id: &str) -> Result<Option<String>> {
    let row: Option<(String,)> = platform.one_as("SELECT dsp_id FROM backups WHERE id=?", [id])?;
    Ok(row.map(|(dsp,)| dsp))
}

/// The backups the platform knows were taken.
pub fn taken(platform: &Db) -> Result<HashSet<String>> {
    let rows: Vec<(String,)> =
        platform.query_as("SELECT id FROM backups WHERE status='succeeded'", [])?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// How long the backup `id` is kept and by which rule, for its entry in the listing.
pub fn kept(platform: &Db, id: &str) -> Result<Value> {
    let sql = "SELECT rule_id,created_at,expires_at,keep_last,skipped FROM backups WHERE id=?";
    platform
        .one(sql, [id])?
        .ok_or_else(|| Error::new("backup_not_found", 404))
}

/// Keeps `listed`, holding `files`, as this platform's own: one the bucket holds and a restored
/// platform doesn't know was taken, so its tab shows it, no file it shares goes before it does,
/// and it expires when it would have.
pub fn adopt(platform: &Db, listed: &Listed, files: &Value) -> Result<()> {
    let kept = &listed.kept;
    platform.exec(
        "INSERT INTO backups(id,dsp_id,rule_id,status,created_at,finished_at,expires_at,keep_last,\
         skipped,size,files) VALUES (?,?,?,'succeeded',?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET \
         status=excluded.status,finished_at=excluded.finished_at,expires_at=excluded.expires_at,\
         size=excluded.size,files=excluded.files,error=NULL",
        params![
            listed.backup,
            listed.dsp,
            kept["rule_id"].as_str(),
            kept["created_at"].as_i64().unwrap_or(listed.taken_at),
            listed.taken_at,
            kept["expires_at"].as_i64(),
            kept["keep_last"].as_i64(),
            kept["skipped"].as_str().unwrap_or("[]"),
            listed.size,
            files.to_string(),
        ],
    )?;
    Ok(())
}

/// The files one of the DSP's backups holds, once it's taken.
pub fn files(platform: &Db, dsp: &str, id: &str) -> Result<(i64, Vec<Value>)> {
    let row: Option<(i64, Option<String>)> = platform.one_as(
        "SELECT created_at,files FROM backups WHERE id=? AND dsp_id=? AND status='succeeded'",
        params![id, dsp],
    )?;
    let (taken, files) = row.ok_or_else(|| Error::new("backup_not_found", 404))?;
    Ok((
        taken,
        serde_json::from_str(&files.ok_or_else(|| Error::new("backup_not_found", 404))?)?,
    ))
}
