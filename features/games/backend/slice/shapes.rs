//! The day's five shapes, the same at every DSP, each harder to judge than the one before.
use super::{ROUNDS, cut::Point};
use dispatch_core::{
    Error, Result,
    db::{Store, n, s},
    foundation::crypto,
};
use rusqlite::params;
use std::f64::consts::TAU;

pub(super) struct Puzzle {
    pub number: i64,
    pub shapes: Vec<Vec<Point>>,
}

/// The fewest corners a round's shape has, how many more it may, and how near its middle a
/// corner may sit, as a share of the way out to the farthest.
const KINDS: [(usize, usize, f64); ROUNDS] = [
    (5, 1, 0.78),
    (6, 2, 0.66),
    (7, 1, 0.52),
    (8, 2, 0.46),
    (10, 2, 0.4),
];
/// How many straight steps draw the curve from one corner to the next.
const STEPS: usize = 12;

/// Corners around a middle, each at its own distance from it, so no two edges ever cross.
/// The last shape's corners go in and out by turns, as a star's do.
pub(super) fn draw(turn: usize, curved: bool, seed: &[u8]) -> Vec<Point> {
    let (fewest, more, nearest) = KINDS[turn];
    let mut rolls = seed.iter().map(|&byte| f64::from(byte) / 255.0);
    let mut roll = || rolls.next().expect("a seed longer than a shape needs");
    let star = turn == ROUNDS - 1;
    let count = fewest + ((more + 1) as f64 * roll()).min(more as f64) as usize;
    let count = if star { count & !1 } else { count };
    let tilt = roll();
    let corners: Vec<_> = (0..count)
        .map(|i| {
            let apart = if star { 0.3 } else { 0.7 };
            let angle = TAU * (i as f64 + tilt + apart * (roll() - 0.5)) / count as f64;
            let far = match (star, i % 2) {
                (true, 0) => 0.82 + 0.18 * roll(),
                (true, _) => nearest + 0.16 * roll(),
                _ => nearest + (1.0 - nearest) * roll(),
            };
            [far * angle.cos(), far * angle.sin()]
        })
        .collect();
    fitted(&if curved { smooth(&corners) } else { corners })
}

/// A closed curve through the corners (Catmull-Rom).
fn smooth(corners: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let at = |i: usize| corners[i % corners.len()];
    (0..corners.len())
        .flat_map(|i| {
            let [before, from, to, after] = [i + corners.len() - 1, i, i + 1, i + 2].map(at);
            (0..STEPS).map(move |step| {
                let t = step as f64 / STEPS as f64;
                [0, 1].map(|k| {
                    let [p, q, r, s] = [before[k], from[k], to[k], after[k]];
                    0.5 * (2.0 * q
                        + (r - p) * t
                        + (2.0 * p - 5.0 * q + 4.0 * r - s) * t * t
                        + (3.0 * q - p - 3.0 * r + s) * t * t * t)
                })
            })
        })
        .collect()
}

/// Sizes a shape to its square, 4000 across, with room around it to begin a cut in.
fn fitted(corners: &[[f64; 2]]) -> Vec<Point> {
    let [x, y] = [0, 1].map(|k| {
        let all = corners.iter().map(|p| p[k]);
        (
            all.clone().fold(f64::MAX, f64::min),
            all.fold(f64::MIN, f64::max),
        )
    });
    let scale = 3300.0 / (x.1 - x.0).max(y.1 - y.0);
    let place = |at: f64, (low, high): (f64, f64)| {
        (2000.0 + scale * (at - (low + high) / 2.0)).round() as i32
    };
    corners
        .iter()
        .map(|p| [place(p[0], x), place(p[1], y)])
        .collect()
}

/// A day's shapes, straight edges and curves by turns.
pub(super) fn shapes(key: &[u8], day: &str) -> Vec<Vec<Point>> {
    let first = usize::from(crypto::hmac(key, &format!("games.slice:{day}"))[0]);
    (0..ROUNDS)
        .map(|turn| {
            let seed = crypto::hmac(key, &format!("games.slice:{day}:{turn}"));
            draw(turn, (first + turn) % 2 == 1, &seed)
        })
        .collect()
}

/// The day's shapes as they were first drawn, which every later opener gets.
pub(super) fn puzzle(db: &Store, day: &str) -> Result<Puzzle> {
    let read = || {
        db.platform.one(
            "SELECT number,shapes FROM games_slice_days WHERE day=?",
            [day],
        )
    };
    let row = match read()? {
        Some(row) => row,
        None => {
            db.platform.exec(
                "INSERT INTO games_slice_days (day,shapes) VALUES (?,?) ON CONFLICT(day) DO NOTHING",
                params![day, serde_json::to_string(&shapes(&db.key, day))?],
            )?;
            read()?.ok_or_else(|| Error::new("slice_missing", 500))?
        }
    };
    Ok(Puzzle {
        number: n(&row, "number"),
        shapes: serde_json::from_str(s(&row, "shapes"))?,
    })
}
