//! Slice: cut a piece of the size asked for off each of the day's five shapes.
pub(crate) mod cut;
mod shapes;

use super::{
    Game,
    daily::{self, Daily, DemoDay, Finished, today},
};
use crate::api::types::{Slice, SliceResult, SliceRound};
use cut::{Line, Point};
use dispatch_core::{Error, Result, accounts::Context, db::Store, ensure, server::http::Frame};
use shapes::puzzle;
use std::f64::consts::TAU;

pub(crate) static GAME: Game = Game {
    page: Frame {
        entry: "games.slice",
        title: "Slice",
        allows: &[],
    },
    daily: Some(&SCORES),
};
pub(crate) static SCORES: Daily = Daily {
    name: "slice",
    played: |turns| Ok((turns.len(), ROUNDS)),
    demo,
    legacy: None,
};

/// How much of its shape each round asks for, in percent.
const GOALS: [f64; 5] = [50.0, 50.0, 100.0 / 3.0, 25.0, 20.0];
pub(crate) const ROUNDS: usize = GOALS.len();

/// The round a line played, or why it can't: it missed the shape.
fn round(shapes: &[Vec<Point>], turn: usize, line: Line) -> Result<SliceRound> {
    let points = cut::points(&shapes[turn], line, GOALS[turn])
        .ok_or_else(|| Error::new("missed_shape", 422))?;
    Ok(SliceRound {
        shape: shapes[turn].clone(),
        line,
        points,
    })
}

fn total(rounds: &[SliceRound]) -> i64 {
    rounds.iter().map(|round| i64::from(round.points)).sum()
}

/// The member's day, after the cut they make when there is one: the day and turn it was made
/// on, and its line. No shape is sent before the one ahead of it has been cut.
pub(crate) fn board(db: &Store, c: &Context, made: Option<(&str, usize, Line)>) -> Result<Slice> {
    let day = today()?;
    let puzzle = puzzle(db, &day)?;
    let before = SCORES.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
    let mut rounds = Vec::with_capacity(ROUNDS);
    for (turn, line) in before.iter().enumerate() {
        rounds.push(round(&puzzle.shapes, turn, serde_json::from_str(line)?)?);
    }
    if let Some((shown, turn, line)) = made {
        ensure(
            day == shown && turn == before.len() && turn < ROUNDS,
            "slice_moved",
            409,
        )?;
        rounds.push(round(&puzzle.shapes, turn, line)?);
        let mut after = before.clone();
        after.push(serde_json::to_string(&line)?);
        let points = (rounds.len() == ROUNDS).then(|| total(&rounds));
        let kept = daily::keep(&SCORES, db, c, &day, &before, &after, points)?;
        ensure(kept, "slice_moved", 409)?;
    }
    let result = if rounds.len() == ROUNDS {
        let (streak, rank) = daily::placed(&SCORES, db, c, &day)?;
        Some(SliceResult { streak, rank })
    } else {
        None
    };
    Ok(Slice {
        number: puzzle.number,
        resets_at: daily::resets_at(&day)?,
        day,
        shape: puzzle.shapes.into_iter().nth(rounds.len()),
        rounds,
        result,
    })
}

/// The line at `angle`, in turns, with `share` percent of the shape on one side.
fn aim(shape: &[Point], angle: f64, share: f64) -> Line {
    let (y, x) = (TAU * angle).sin_cos();
    let at = |aside: f64| {
        [-3000.0, 3000.0].map(|along| {
            [along * x - aside * y, along * y + aside * x].map(|k| (2000.0 + k).round() as i32)
        })
    };
    let (mut low, mut high) = (-2500.0, 2500.0);
    for _ in 0..16 {
        let middle = f64::midpoint(low, high);
        if cut::side(shape, at(middle)) > share {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(low)
}

/// A demo player's five cuts, each up to 8% out.
fn demo(db: &Store, &DemoDay { day, roll, .. }: &DemoDay<'_>) -> Result<Option<Finished>> {
    let puzzle = puzzle(db, day)?;
    let (mut lines, mut rounds) = (Vec::with_capacity(ROUNDS), Vec::with_capacity(ROUNDS));
    for (turn, shape) in puzzle.shapes.iter().enumerate() {
        let off = ((roll + 37 * turn) % 80) as f64 / 10.0;
        let line = aim(shape, (roll + 53 * turn) as f64 / 256.0, GOALS[turn] - off);
        lines.push(serde_json::to_string(&line)?);
        rounds.push(round(&puzzle.shapes, turn, line)?);
    }
    Ok(Some((lines, total(&rounds))))
}

#[cfg(test)]
#[path = "../../tests/backend/slice.rs"]
mod tests;
