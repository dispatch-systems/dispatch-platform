//! The first play at any DSP sets the same five colors for everyone.
use super::{ROUNDS, color::Lab};
use dispatch_core::{
    Result,
    db::{Store, n, s},
    foundation::crypto,
};
use rusqlite::params;
use std::{collections::HashMap, sync::LazyLock};

pub(super) struct Shade {
    pub name: String,
    pub hex: String,
}

struct Candidate {
    name: &'static str,
    hex: &'static str,
    lab: Lab,
    familiar: bool,
}

static COLORS: LazyLock<Vec<Candidate>> = LazyLock::new(|| {
    include_str!("colors.txt")
        .lines()
        .map(|line| {
            let (hex, name) = line.split_once(' ').expect("hex and name");
            let familiar = name.split_whitespace().any(|word| {
                matches!(
                    word,
                    "Red"
                        | "Blue"
                        | "Green"
                        | "Yellow"
                        | "Orange"
                        | "Purple"
                        | "Pink"
                        | "Rose"
                        | "Brown"
                        | "Grey"
                        | "Gray"
                        | "Black"
                        | "White"
                        | "Violet"
                        | "Gold"
                        | "Teal"
                        | "Cyan"
                        | "Lime"
                        | "Turquoise"
                        | "Lavender"
                        | "Mint"
                        | "Peach"
                        | "Coral"
                )
            });
            Candidate {
                name,
                hex,
                lab: Lab::from_hex(hex).expect("color list hex"),
                familiar,
            }
        })
        .collect()
});

/// Use all the least-used shades before starting another lap. Prefer an explicit color
/// clue early and an unusual name late. Near the end of a lap, take the most distinct
/// remaining shade if none clears the usual separation.
pub(super) fn pick(used: &HashMap<String, i64>, seed: &[u8]) -> Vec<Shade> {
    let count = |color: &Candidate| used.get(color.hex).copied().unwrap_or_default();
    let fewest = COLORS.iter().map(count).min().unwrap_or_default();
    let mut fresh: Vec<_> = COLORS.iter().filter(|c| count(c) == fewest).collect();
    if fresh.len() < ROUNDS {
        fresh.extend(COLORS.iter().filter(|c| count(c) == fewest + 1));
    }
    let mut chosen: Vec<&Candidate> = Vec::new();
    for (round, bytes) in seed.chunks_exact(4).take(ROUNDS).enumerate() {
        let start =
            u32::from_be_bytes(bytes.try_into().expect("four bytes")) as usize % fresh.len();
        let mut best = None;
        for index in (0..fresh.len()).map(|i| (start + i) % fresh.len()) {
            let color = fresh[index];
            let spread = chosen
                .iter()
                .map(|other| color.lab.difference(other.lab))
                .fold(22.0, f64::min);
            let clue = match round {
                0 => color.familiar,
                4 => !color.familiar,
                _ => true,
            };
            let priority = (-count(color), spread, clue);
            if best.is_none_or(|(previous, _)| priority > previous) {
                best = Some((priority, index));
            }
            if priority == (-fewest, 22.0, true) {
                break;
            }
        }
        chosen.push(fresh.swap_remove(best.expect("more than five colors").1));
    }
    chosen
        .into_iter()
        .map(|c| Shade {
            name: c.name.to_owned(),
            hex: c.hex.to_owned(),
        })
        .collect()
}

fn saved(db: &Store, day: &str) -> Result<Vec<Shade>> {
    Ok(db
        .platform
        .all(
            "SELECT name,hex FROM games_huey_days WHERE day=? ORDER BY turn",
            [day],
        )?
        .iter()
        .map(|r| Shade {
            name: s(r, "name").to_owned(),
            hex: s(r, "hex").to_owned(),
        })
        .collect())
}

pub(super) fn palette(db: &Store, day: &str) -> Result<Vec<Shade>> {
    let existing = saved(db, day)?;
    if !existing.is_empty() {
        return Ok(existing);
    }
    let seed = crypto::hmac(&db.key, &format!("games.huey:{day}"));
    db.platform.transaction(|| {
        // Take the write lock before counting. If another opener already took this day,
        // read its complete palette instead.
        if db.platform.exec(
            "INSERT OR IGNORE INTO games_huey_days(day,turn,name,hex) VALUES (?,0,'','')",
            [day],
        )? == 0
        {
            return saved(db, day);
        }
        let used = db
            .platform
            .all(
                "SELECT hex,count(*) AS days FROM games_huey_days GROUP BY hex",
                [],
            )?
            .iter()
            .map(|row| (s(row, "hex").to_owned(), n(row, "days")))
            .collect();
        let colors = pick(&used, &seed);
        for (turn, color) in colors.iter().enumerate() {
            db.platform.exec(
                "INSERT OR REPLACE INTO games_huey_days(day,turn,name,hex) VALUES (?,?,?,?)",
                params![day, turn as i64, color.name, color.hex],
            )?;
        }
        Ok(colors)
    })
}
