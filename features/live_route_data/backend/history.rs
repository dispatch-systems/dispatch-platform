//! A separate, read-only survey index. No application database connection is held
//! while reading the archive and a country view never opens a building record.
use super::numbers;
use dispatch_core::{
    Error, Result, State, ensure,
    foundation::validate,
    server::http::{
        input::{Input, Reply, optional_text, query_number},
        route::{Grant, PlatformOwner},
    },
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use std::{io::Read, path::Path, sync::Arc};
use tokio::sync::Semaphore;

static READS: Semaphore = Semaphore::const_new(4);
const MAX_TILE: usize = 16384 * 16384 - 1;
const PAGE: usize = 256;

fn unavailable() -> Error {
    Error::new("map_history_unavailable", 503)
}

enum View {
    Summary,
    Clusters(String),
    Areas(String, String, usize),
    Buildings(usize),
}

fn request(q: &Value) -> Result<View> {
    if q.get("day").is_some() {
        validate::fields(q, &["day"])?;
        let day = validate::text(q, "day", 10, 10)?;
        dispatch_core::foundation::clock::date(day)?;
        return Ok(View::Clusters(day.into()));
    }
    if q.get("tile").is_some() {
        validate::fields(q, &["tile"])?;
        return Ok(View::Buildings(query_number(q, "tile", 0, 0, MAX_TILE)?));
    }
    if q.get("state").is_some() {
        validate::fields(q, &["state", "search", "offset"])?;
        let code = validate::text(q, "state", 2, 2)?;
        ensure(
            code.bytes().all(|c| c.is_ascii_uppercase()),
            "invalid_input",
            400,
        )?;
        return Ok(View::Areas(
            code.into(),
            optional_text(q, "search", 80)?.to_owned(),
            query_number(q, "offset", 0, 0, MAX_TILE)?,
        ));
    }
    validate::fields(q, &[])?;
    Ok(View::Summary)
}

pub(crate) async fn read(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    let limit = READS.try_acquire().map_err(|_| unavailable())?;
    let (view, input) = state
        .read(move |db| {
            access.authorize(db, &input)?;
            Ok((request(&input.query)?, input))
        })
        .await?;
    let root = state.config.environment_root().join("route-maps");
    let base = numbers::version(&state.config);
    let fixture = state.config.fixture;
    let reply = tokio::task::spawn_blocking(move || {
        let _permit = limit;
        load(&root, base.as_deref(), fixture, view)
    })
    .await
    .map_err(|_| unavailable())??;
    state
        .read(move |db| access.authorize(db, &input).map(|_| ()))
        .await?;
    Ok(reply)
}

fn load(root: &Path, base: Option<&str>, fixture: bool, view: View) -> Result<Reply> {
    let file = root.join("history.sqlite");
    if !file.try_exists().map_err(|_| unavailable())? {
        ensure(
            matches!(view, View::Summary),
            "map_history_unavailable",
            503,
        )?;
        return Ok(Reply::json(
            json!({"days": [], "fixture": fixture, "base":base}),
        ));
    }
    let mut db = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| unavailable())?;
    let tx = db.transaction().map_err(|_| unavailable())?;
    let latest: Option<String> = tx
        .query_row(
            "SELECT report FROM days ORDER BY day DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| unavailable())?;
    let Some(last) = latest else {
        ensure(
            matches!(view, View::Summary),
            "map_history_unavailable",
            503,
        )?;
        return Ok(Reply::json(json!({"days": [],"base":base})));
    };
    let current: Value = serde_json::from_str(&last).map_err(|_| unavailable())?;
    let reply = match view {
        View::Summary => {
            let mut statement = tx
                .prepare("SELECT report FROM days ORDER BY day DESC LIMIT 366")
                .map_err(|_| unavailable())?;
            let mut days = Vec::new();
            let mut rows = statement.query([]).map_err(|_| unavailable())?;
            while let Some(row) = rows.next().map_err(|_| unavailable())? {
                let record: String = row.get(0).map_err(|_| unavailable())?;
                let mut value: Value = serde_json::from_str(&record).map_err(|_| unavailable())?;
                value
                    .as_object_mut()
                    .ok_or_else(unavailable)?
                    .remove("stamp");
                days.push(value);
            }
            days.reverse();
            let size = file.metadata().map_err(|_| unavailable())?.len();
            Reply::json(json!({"days":days,"size":size,"base":base,"sample":fixture}))
        }
        View::Clusters(day) => {
            let data: Vec<u8> = tx
                .query_row(
                    "SELECT data FROM clusters WHERE day<=?1 ORDER BY day DESC LIMIT 1",
                    [day],
                    |r| r.get(0),
                )
                .map_err(|_| unavailable())?;
            ensure(data.len() <= 1_000_000, "map_history_unavailable", 503)?;
            Reply::download(
                "application/gzip",
                "areas.json.gz",
                Some(data.len() as u64),
                data.into(),
            )
        }
        View::Areas(state, search, offset) => {
            let mut query = tx.prepare(
                "SELECT id,name,series FROM cells WHERE state=?1 AND instr(lower(name),lower(?2))>0
                 ORDER BY name,id LIMIT ?3 OFFSET ?4"
            ).map_err(|_| unavailable())?;
            let mut rows = query
                .query(rusqlite::params![
                    state,
                    search,
                    (PAGE + 1) as i64,
                    offset as i64
                ])
                .map_err(|_| unavailable())?;
            let mut areas = Vec::new();
            while let Some(row) = rows.next().map_err(|_| unavailable())? {
                let id: u32 = row.get(0).map_err(|_| unavailable())?;
                let name: String = row.get(1).map_err(|_| unavailable())?;
                let series: String = row.get(2).map_err(|_| unavailable())?;
                let series: Value = serde_json::from_str(&series).map_err(|_| unavailable())?;
                areas.push(json!({"id":id,"name":name,"series":series}));
            }
            let more = areas.len() > PAGE;
            areas.truncate(PAGE);
            Reply::json(json!({"areas":areas,"more":more}))
        }
        View::Buildings(id) => {
            let data: Vec<u8> = tx
                .query_row(
                    "SELECT data FROM details WHERE id=?1 AND length(data)<=4000000",
                    [id as i64],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|_| unavailable())?
                .ok_or_else(|| Error::new("not_found", 404))?;
            // Already compressed offline. Leave the bytes intact through
            // the authenticated transfer and decompress only the selected tile.
            Reply::download(
                "application/gzip",
                "buildings.json.gz",
                Some(data.len() as u64),
                data.into(),
            )
        }
    };
    // Don't surface withdrawn shared history, including during a generation switch.
    let shared = current["shared"].as_str().ok_or_else(unavailable)?;
    if !shared.is_empty() {
        let mut text = String::new();
        std::fs::File::open(root.join("shared/current.json"))
            .map_err(|_| unavailable())?
            .take(1025)
            .read_to_string(&mut text)
            .map_err(|_| unavailable())?;
        let active: Value = serde_json::from_str(&text).map_err(|_| unavailable())?;
        ensure(
            active["version"] == shared
                && active["base"] == current["base"]
                && active["base"].as_str() == base
                && active["edition"] == current["edition"]
                && active["bounds"].as_array().is_some_and(|b| b.len() == 4),
            "map_history_unavailable",
            503,
        )?;
    }
    Ok(reply)
}
