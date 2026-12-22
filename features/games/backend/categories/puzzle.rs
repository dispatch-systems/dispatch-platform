//! One persisted permutation per day. Clients only see positions in that shuffle.
use dispatch_core::{
    Error, Result,
    db::{Store, n, s},
    foundation::crypto,
};
use rusqlite::params;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize)]
pub(super) struct Group {
    pub title: String,
    pub words: [String; 4],
}
pub(super) static LIBRARY: LazyLock<BTreeMap<String, [Group; 4]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("puzzles.json")).expect("checked Categories library")
});

pub(super) struct Puzzle {
    pub number: usize,
    pub groups: &'static [Group; 4],
    pub order: [u8; 16],
}

pub(super) fn puzzle(db: &Store, day: &str) -> Result<Puzzle> {
    let read = || {
        db.platform.one(
            "SELECT number, source, tiles FROM games_categories_days WHERE day=?",
            [day],
        )
    };
    let row = match read()? {
        Some(row) => row,
        None => {
            let mut tiles: [u8; 16] = std::array::from_fn(|i| i as u8);
            let random: [u8; 32] = crypto::random()?;
            tiles.sort_by_key(|&i| {
                let at = 2 * usize::from(i);
                (random[at], random[at + 1])
            });
            // Choose among the least-used boards inside the insert. Concurrent first
            // visits agree on the winner and cannot separately consume a puzzle.
            let sources = serde_json::to_string(&LIBRARY.keys().collect::<Vec<_>>())?;
            db.platform.exec(
                "INSERT INTO games_categories_days(day,source,tiles)
                 SELECT ?1, pool.value, ?2 FROM json_each(?3) pool
                 LEFT JOIN games_categories_days used ON used.source=pool.value
                 GROUP BY pool.value ORDER BY count(used.day), random() LIMIT 1
                 ON CONFLICT(day) DO NOTHING",
                params![day, serde_json::to_string(&tiles)?, sources],
            )?;
            read()?.ok_or_else(|| Error::new("categories_missing", 500))?
        }
    };
    let groups = LIBRARY
        .get(s(&row, "source"))
        .ok_or_else(|| Error::new("categories_missing", 500))?;
    Ok(Puzzle {
        number: n(&row, "number") as usize,
        groups,
        order: serde_json::from_str(s(&row, "tiles"))?,
    })
}
