//! Pin City: put a pin where each of the day's five cities is on a map of the lower 48.
pub(crate) mod cities;

use super::daily::{self, Game::PinCity as SCORES, Turn, day_before, short_name, today};
use crate::api::types::{PinCity, PinCityResult, PinCityRound};
use cities::{City, Spot, miles, puzzle};
use dispatch_core::{Result, accounts::Context, db::Store, ensure, server::http::Frame};
use std::f64::consts::TAU;

pub const GAME: Frame = Frame {
    entry: "games.pin_city",
    title: "Pin City",
    allows: &[],
};

pub(crate) const ROUNDS: usize = 5;

/// 100 points within 25 miles, and one less for every five after that.
fn score(miles: u32) -> u8 {
    let lost = f64::from(miles.saturating_sub(25)) / 5.0;
    (100.0 - lost).round().max(0.0) as u8
}

/// A city as it is asked for: with its state when another has its name.
fn ask(city: &City) -> String {
    if city.shared {
        format!("{}, {}", city.name, city.state)
    } else {
        city.name.clone()
    }
}

fn round(city: &City, pin: Spot) -> PinCityRound {
    let miles = miles(pin, city.at);
    PinCityRound {
        city: city.name.clone(),
        state: city.state.clone(),
        at: city.at,
        pin,
        miles,
        points: score(miles),
    }
}

fn total(rounds: &[PinCityRound]) -> i64 {
    rounds.iter().map(|round| i64::from(round.points)).sum()
}

/// The member's day, after the pin they place when there is one: the day and turn it was
/// placed on, and where. No city's place is sent before the pin for it has been kept.
pub(crate) fn board(
    db: &Store,
    c: &Context,
    placed: Option<(&str, usize, Spot)>,
) -> Result<PinCity> {
    let day = today()?;
    let puzzle = puzzle(db, &day)?;
    let before = SCORES.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
    let mut rounds = Vec::with_capacity(ROUNDS);
    for (city, pin) in puzzle.cities.iter().zip(&before) {
        rounds.push(round(city, serde_json::from_str(pin)?));
    }
    if let Some((shown, turn, pin)) = placed {
        ensure(
            day == shown && turn == before.len() && turn < ROUNDS,
            "pin_city_moved",
            409,
        )?;
        rounds.push(round(&puzzle.cities[turn], pin));
        let mut after = before.clone();
        after.push(serde_json::to_string(&pin)?);
        let kept = SCORES.keep_turn(
            db,
            &Turn {
                dsp: &c.dsp.id,
                user: &c.acting.id,
                name: &short_name(c),
                ranked: !c.acting.platform_owner,
                day: &day,
                yesterday: &day_before(&day)?,
                before: &before,
                after: &after,
                points: (rounds.len() == ROUNDS).then(|| total(&rounds)),
            },
        )?;
        ensure(kept, "pin_city_moved", 409)?;
    }
    let result = if rounds.len() == ROUNDS {
        let scores = daily::standings(SCORES, db, c, &day, daily::Period::Today, true)?;
        Some(PinCityResult {
            streak: scores.mine.streak,
            rank: scores.rows.iter().find(|row| row.you).map(|row| row.rank),
        })
    } else {
        None
    };
    Ok(PinCity {
        number: puzzle.number,
        resets_at: daily::resets_at(&day)?,
        day,
        ask: puzzle.cities.get(rounds.len()).map(ask),
        rounds,
        result,
    })
}

/// A preview player's five pins, each up to 255 miles or so out, and what they score.
pub(super) fn demo_play(db: &Store, day: &str, roll: usize) -> Result<(Vec<String>, i64)> {
    let puzzle = puzzle(db, day)?;
    let (mut pins, mut rounds) = (Vec::with_capacity(ROUNDS), Vec::with_capacity(ROUNDS));
    for (turn, city) in puzzle.cities.iter().enumerate() {
        let out = ((roll + 61 * turn) % 256) as f64 * 3.3;
        let (y, x) = (TAU * ((roll + 97 * turn) % 256) as f64 / 256.0).sin_cos();
        let pin = [0, 1].map(|k| {
            let at = city.at[k] + (out * [x, y][k]).round() as i32;
            at.clamp(*cities::MAP[k].start(), *cities::MAP[k].end())
        });
        pins.push(serde_json::to_string(&pin)?);
        rounds.push(round(city, pin));
    }
    Ok((pins, total(&rounds)))
}

#[cfg(test)]
#[path = "../../tests/backend/pin_city.rs"]
mod tests;
