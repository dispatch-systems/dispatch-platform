//! The day's five shapes, drawn at random and the same at every DSP.
use super::{ROUNDS, cut::Point};
use dispatch_core::{
    Error, Result,
    db::{Store, n, s},
    foundation::crypto,
};
use rusqlite::params;
use std::f64::consts::{PI, TAU};

pub(super) struct Puzzle {
    pub number: i64,
    pub shapes: Vec<Vec<Point>>,
}

/// What a shape is like, before chance has its say. Each is drawn with straight edges or
/// curves, which makes eight kinds.
#[derive(Clone, Copy)]
enum Form {
    /// A few corners, none far in.
    Plain,
    /// Many corners, near the middle and far from it.
    Jagged,
    /// Arms of uneven lengths.
    Star,
    /// Round but for one deep bite.
    Bitten,
}
const FORMS: [Form; 4] = [Form::Plain, Form::Jagged, Form::Star, Form::Bitten];
/// How many straight steps draw the curve from one corner to the next.
const STEPS: usize = 12;

/// Bytes to draw a day from: more than its longest shapes take.
pub(super) type Seed = [u8; 256];

/// A day's shapes: five of the eight kinds in any order, so no two are alike, each with its
/// own corners, stretch and tilt.
pub(super) fn shapes(seed: &Seed) -> Vec<Vec<Point>> {
    let mut rolls = seed.iter().map(|&byte| f64::from(byte) / 256.0);
    let mut roll = move || rolls.next().expect("a seed longer than a day needs");
    let mut kinds: Vec<_> = FORMS
        .into_iter()
        .flat_map(|form| [(form, false), (form, true)])
        .collect();
    (0..ROUNDS)
        .map(|_| {
            let pick = (kinds.len() as f64 * roll()) as usize;
            let (form, curved) = kinds.swap_remove(pick);
            let (narrow, tilt) = (0.55 + 0.45 * roll(), TAU * roll());
            let corners = corners(form, &mut roll);
            let edge = if curved { smooth(&corners) } else { corners };
            // Narrowed one way and then turned, so a long shape lies at any slant.
            let edge = edge.iter().map(|&(angle, far)| {
                let (x, y) = (far * angle.cos(), narrow * far * angle.sin());
                [
                    x * tilt.cos() - y * tilt.sin(),
                    x * tilt.sin() + y * tilt.cos(),
                ]
            });
            fitted(&edge.collect::<Vec<_>>())
        })
        .collect()
}

/// Corners around a middle, each an angle and its own distance out. The edge goes around
/// once, so it never crosses itself.
fn corners(form: Form, roll: &mut impl FnMut() -> f64) -> Vec<(f64, f64)> {
    let mut between = |low: f64, high: f64| low + (high - low) * roll();
    let count = match form {
        Form::Plain => between(5.0, 8.0) as usize,
        Form::Jagged => between(8.0, 12.0) as usize,
        Form::Star => 2 * between(4.0, 8.0) as usize,
        Form::Bitten => between(8.0, 11.0) as usize,
    };
    (0..count)
        .map(|i| {
            let far = match (form, i) {
                (Form::Plain, _) => between(0.65, 1.0),
                (Form::Jagged, _) => between(0.4, 1.0),
                (Form::Star, _) if i % 2 == 1 => between(0.35, 0.55),
                (Form::Star, _) => between(0.65, 1.0),
                (Form::Bitten, 0 | 1) => between(0.2, 0.4),
                (Form::Bitten, _) => between(0.8, 1.0),
            };
            let angle = TAU * (i as f64 + between(-0.3, 0.3)) / count as f64;
            (angle, far)
        })
        .collect()
}

/// The corners joined by curves, the distance easing from each one's to the next's.
fn smooth(corners: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let nexts = corners.iter().cycle().skip(1);
    corners
        .iter()
        .zip(nexts)
        .flat_map(|(&(angle, far), &(next, then))| {
            let turn = (next - angle).rem_euclid(TAU);
            (0..STEPS).map(move |step| {
                let along = step as f64 / STEPS as f64;
                let eased = (1.0 - (PI * along).cos()) / 2.0;
                (angle + turn * along, far + (then - far) * eased)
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
                params![day, serde_json::to_string(&shapes(&crypto::random()?))?],
            )?;
            read()?.ok_or_else(|| Error::new("slice_missing", 500))?
        }
    };
    Ok(Puzzle {
        number: n(&row, "number"),
        shapes: serde_json::from_str(s(&row, "shapes"))?,
    })
}
