//! Pin City: put a pin where each of the day's five cities is on a map of the lower 48.
pub(crate) mod cities;

use super::{
    Game,
    daily::{self, Daily, DemoDay, Finished, MemberDay, today},
};
use crate::api::types::{PinCity, PinCityRound};
use cities::{City, Spot, miles, puzzle};
use dispatch_core::{Result, accounts::Context, db::Store, server::http::Frame};
use std::f64::consts::TAU;

pub(crate) static GAME: Game = Game {
    page: Frame {
        entry: "games.pin_city",
        title: "Pin City",
        allows: &[],
    },
    daily: Some(&SCORES),
};
pub(crate) static SCORES: Daily = Daily {
    name: "pin_city",
    played: |turns| Ok((turns.len(), ROUNDS)),
    demo,
    legacy: None,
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
    let mut mine = MemberDay::read(&SCORES, db, c, day)?;
    let mut rounds = Vec::with_capacity(ROUNDS);
    for (city, pin) in puzzle.cities.iter().zip(&mine.turns) {
        rounds.push(round(city, serde_json::from_str(pin)?));
    }
    if let Some((shown, turn, pin)) = placed {
        mine.expect(shown, turn == mine.turns.len() && turn < ROUNDS)?;
        rounds.push(round(&puzzle.cities[turn], pin));
        mine.turns.push(serde_json::to_string(&pin)?);
        mine.keep((rounds.len() == ROUNDS).then(|| total(&rounds)))?;
    }
    let over = rounds.len() == ROUNDS;
    let result = over.then(|| mine.placed()).transpose()?;
    Ok(PinCity {
        number: puzzle.number,
        resets_at: daily::resets_at(&mine.day)?,
        day: mine.day,
        ask: puzzle.cities.get(rounds.len()).map(ask),
        rounds,
        result,
    })
}

/// A demo player's five pins, each up to 255 miles or so out.
fn demo(db: &Store, &DemoDay { day, roll, .. }: &DemoDay<'_>) -> Result<Option<Finished>> {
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
    Ok(Some((pins, total(&rounds))))
}

#[cfg(test)]
#[path = "../../tests/backend/pin_city.rs"]
mod tests;
