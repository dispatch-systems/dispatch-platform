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

static PREVIEW_STREETS: Semaphore = Semaphore::const_new(3);
static READS: Semaphore = Semaphore::const_new(4);
const MAX_TILE: usize = 16384 * 16384 - 1;
const PAGE: usize = 256;

fn unavailable() -> Error {
    Error::new("map_history_unavailable", 503)
}

enum View {
    Summary,
    Clusters(String),
    Window(Window),
    Places(String, usize, String),
    Areas(String, String, usize, usize),
    Buildings(usize),
    Street(usize, usize, usize),
}

struct Window {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    dates: Option<(String, String)>,
}

impl Window {
    fn parse(q: &Value) -> Result<Self> {
        validate::fields(q, &["x", "y", "width", "height", "from", "to"])?;
        let x = query_number(q, "x", 16384, 0, 16383)?;
        let y = query_number(q, "y", 16384, 0, 16383)?;
        let width = query_number(q, "width", 0, 1, 64.min(16384 - x))?;
        let height = query_number(q, "height", 0, 1, 64.min(16384 - y))?;
        let dates = if q.get("from").is_some() || q.get("to").is_some() {
            let from = validate::text(q, "from", 10, 10)?;
            let to = validate::text(q, "to", 10, 10)?;
            dispatch_core::foundation::clock::date(from)?;
            dispatch_core::foundation::clock::date(to)?;
            ensure(from <= to, "invalid_input", 400)?;
            Some((from.into(), to.into()))
        } else {
            None
        };
        Ok(Self {
            x,
            y,
            width,
            height,
            dates,
        })
    }

    fn read(&self, tx: &Connection) -> Result<Reply> {
        // Consecutive ids in one column are consecutive rows at zoom 14.
        // At street scale just look up which cells exist. The tile itself
        // supplies both dates, including when the owner switches dates.
        let sql = if self.dates.is_some() {
            "SELECT id,series FROM cells WHERE id BETWEEN ?1 AND ?2"
        } else {
            "SELECT id FROM cells WHERE id BETWEEN ?1 AND ?2"
        };
        let mut query = tx.prepare(sql).map_err(|_| unavailable())?;
        let mut cells = Vec::new();
        for x in self.x..self.x + self.width {
            let first = x * 16384 + self.y;
            let mut rows = query
                .query([first as i64, (first + self.height - 1) as i64])
                .map_err(|_| unavailable())?;
            while let Some(row) = rows.next().map_err(|_| unavailable())? {
                let id: u32 = row.get(0).map_err(|_| unavailable())?;
                if let Some((from, to)) = &self.dates {
                    let series: String = row.get(1).map_err(|_| unavailable())?;
                    let events: Vec<(&str, u32, u32, u32)> =
                        serde_json::from_str(&series).map_err(|_| unavailable())?;
                    let at = |day: &str| {
                        events
                            .iter()
                            .rev()
                            .find(|e| e.0 <= day)
                            .map(|e| [e.1, e.2, e.3])
                            .unwrap_or_default()
                    };
                    cells.push(json!([id, at(from), at(to)]));
                } else {
                    cells.push(json!([id]));
                }
            }
        }
        Ok(Reply::json(Value::Array(cells)))
    }
}

fn places(tx: &Connection, term: &str, number: usize, near: &str) -> Result<Reply> {
    // Search the public prefix index. Never open a compressed building
    // history on the server. Bound the work even for a common street.
    let mut statement = tx.prepare(
        "SELECT term,id,low,high FROM places WHERE term >= ?1 AND term < ?2 ORDER BY term,id LIMIT 512"
    ).map_err(|_| unavailable())?;
    let mut rows = statement
        .query([term, &format!("{term}\u{10ffff}")])
        .map_err(|_| unavailable())?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(|_| unavailable())? {
        let name: String = row.get(0).map_err(|_| unavailable())?;
        let id: u32 = row.get(1).map_err(|_| unavailable())?;
        let low: i64 = row.get(2).map_err(|_| unavailable())?;
        let high: i64 = row.get(3).map_err(|_| unavailable())?;
        if (number != 0 && !(low..=high).contains(&(number as i64)))
            || (!near.is_empty() && !name.to_ascii_lowercase().contains(near))
        {
            continue;
        }
        found.push(json!({"name": name, "id": id}));
        if found.len() == 12 {
            break;
        }
    }
    Ok(Reply::json(Value::Array(found)))
}

fn request(q: &Value) -> Result<View> {
    if q.get("street").is_some() {
        validate::fields(q, &["street", "x", "y"])?;
        let z = query_number(q, "street", 0, 4, 14)?;
        let side = 1 << z;
        let x = query_number(q, "x", side, 0, side - 1)?;
        let y = query_number(q, "y", side, 0, side - 1)?;
        return Ok(View::Street(z, x, y));
    }
    if q.get("x").is_some() {
        return Ok(View::Window(Window::parse(q)?));
    }
    if q.get("find").is_some() {
        validate::fields(q, &["find", "number", "near"])?;
        return Ok(View::Places(
            validate::text(q, "find", 2, 100)?.to_owned(),
            query_number(q, "number", 0, 0, 999_999_999)?,
            optional_text(q, "near", 80)?.to_ascii_lowercase(),
        ));
    }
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
        validate::fields(q, &["state", "search", "offset", "limit"])?;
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
            query_number(q, "limit", PAGE, 1, PAGE)?,
        ));
    }
    validate::fields(q, &[])?;
    Ok(View::Summary)
}

pub(crate) async fn read(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    // Local street tiles arrive in bursts. They must never consume the
    // slots used for reading the coverage window or building histories.
    let limit = if state.config.fixture && input.query.get("street").is_some() {
        PREVIEW_STREETS.acquire().await.map_err(|_| unavailable())?
    } else {
        READS.try_acquire().map_err(|_| unavailable())?
    };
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

// The per-tile publication check only needs these fields, not the daily
// breakdown of every state. Revalidate against the live descriptor after I/O.
#[derive(serde::Deserialize)]
struct Edition {
    shared: String,
    // Unshared reports can omit the publication metadata.
    base: Option<String>,
    edition: Option<String>,
}

fn load(root: &Path, base: Option<&str>, fixture: bool, view: View) -> Result<Reply> {
    let backdrop = root.join("backdrop.sqlite");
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
    let current: Edition = serde_json::from_str(&last).map_err(|_| unavailable())?;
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
            let mut result = json!({"size":size,"base":base,"sample":fixture,
                "streets":fixture && backdrop.is_file()});
            result["days"] = Value::Array(days);
            Reply::json(result)
        }
        View::Street(z, x, y) => {
            ensure(fixture, "not_found", 404)?;
            let streets = Connection::open_with_flags(backdrop, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| unavailable())?;
            let data: Vec<u8> = streets
                .query_row(
                    "SELECT data FROM streets WHERE z=?1 AND x=?2 AND y=?3",
                    [z as i64, x as i64, y as i64],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|_| unavailable())?
                .unwrap_or_default();
            ensure(data.len() <= 2_000_000, "map_history_unavailable", 503)?;
            Reply::download(
                "application/gzip",
                "street.pbf.gz",
                Some(data.len() as u64),
                data.into(),
            )
        }
        View::Window(window) => window.read(&tx)?,
        View::Places(term, number, near) => places(&tx, &term, number, &near)?,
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
        View::Areas(state, search, offset, limit) => {
            let mut query = tx.prepare(
                "SELECT id,name,series FROM cells WHERE state=?1 AND instr(lower(name),lower(?2))>0
                 ORDER BY name,id LIMIT ?3 OFFSET ?4"
            ).map_err(|_| unavailable())?;
            let mut rows = query
                .query(rusqlite::params![
                    state,
                    search,
                    (limit + 1) as i64,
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
            let more = areas.len() > limit;
            areas.truncate(limit);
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
    if !current.shared.is_empty() {
        let (Some(report_base), Some(edition)) = (current.base, current.edition) else {
            return Err(unavailable());
        };
        let mut text = String::new();
        std::fs::File::open(root.join("shared/current.json"))
            .map_err(|_| unavailable())?
            .take(1025)
            .read_to_string(&mut text)
            .map_err(|_| unavailable())?;
        let active: Value = serde_json::from_str(&text).map_err(|_| unavailable())?;
        ensure(
            active["version"] == current.shared
                && active["base"] == report_base
                && active["base"].as_str() == base
                && active["edition"] == edition
                && active["bounds"].as_array().is_some_and(|b| b.len() == 4),
            "map_history_unavailable",
            503,
        )?;
    }
    Ok(reply)
}
