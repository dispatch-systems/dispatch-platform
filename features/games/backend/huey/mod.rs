//! Huey: build a daily palette one named shade at a time.
mod color;
mod palette;

use super::{
    Game,
    daily::{self, Daily, DemoDay, Finished, today},
};
use crate::api::types::{DailyResult, Huey, HueyRound};
use dispatch_core::{
    Result,
    accounts::Context,
    db::{Store, n},
    ensure,
    server::http::Frame,
};
use palette::{Shade, palette};

pub(crate) static GAME: Game = Game {
    page: Frame {
        entry: "games.huey",
        title: "Huey",
        allows: &[],
    },
    daily: Some(&SCORES),
};
pub(crate) static SCORES: Daily = Daily {
    name: "huey",
    played: |turns| Ok((turns.len(), ROUNDS)),
    demo,
    legacy: None,
};
pub(crate) const ROUNDS: usize = 5;

// Never return a target until the guess for that round has been kept.
fn comparisons(colors: &[Shade], guesses: &[String]) -> Result<Vec<HueyRound>> {
    guesses
        .iter()
        .zip(colors)
        .map(|(guess, color)| {
            Ok(HueyRound {
                reported: false,
                name: color.name.clone(),
                guess: guess.clone(),
                target: color.hex.clone(),
                points: color::score(guess, &color.hex)?,
            })
        })
        .collect()
}

fn board(
    db: &Store,
    c: &Context,
    day: String,
    colors: &[Shade],
    mut rounds: Vec<HueyRound>,
) -> Result<Huey> {
    for row in db.platform.all(
        "SELECT turn FROM games_huey_reports WHERE dsp_id=? AND user_id=? AND day=?",
        [&c.dsp.id, &c.acting.id, &day],
    )? {
        if let Some(round) = rounds.get_mut(n(&row, "turn") as usize) {
            round.reported = true;
        }
    }
    let result = if rounds.len() == ROUNDS {
        let (streak, rank) = daily::placed(&SCORES, db, c, &day)?;
        Some(DailyResult { streak, rank })
    } else {
        None
    };
    Ok(Huey {
        number: db.platform.count(
            "SELECT count(*) FROM games_huey_days WHERE turn=0 AND day<=?",
            [&day],
        )?,
        resets_at: daily::resets_at(&day)?,
        result,
        day,
        name: colors.get(rounds.len()).map(|c| c.name.clone()),
        rounds,
    })
}

pub(crate) fn day(db: &Store, c: &Context) -> Result<Huey> {
    let day = today()?;
    let guesses = SCORES.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
    let colors = palette(db, &day)?;
    board(db, c, day, &colors, comparisons(&colors, &guesses)?)
}

pub(crate) fn guess(db: &Store, c: &Context, hex: &str, shown: &str, turn: usize) -> Result<Huey> {
    let day = today()?;
    let before = SCORES.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
    ensure(
        day == shown && turn == before.len() && turn < ROUNDS,
        "huey_moved",
        409,
    )?;
    let mut after = before.clone();
    after.push(hex.to_ascii_uppercase());
    let colors = palette(db, &day)?;
    let rounds = comparisons(&colors, &after)?;
    let points = (rounds.len() == ROUNDS).then(|| rounds.iter().map(|r| i64::from(r.points)).sum());
    let kept = daily::keep(&SCORES, db, c, &day, &before, &after, points)?;
    ensure(kept, "huey_moved", 409)?;
    board(db, c, day, &colors, rounds)
}

/// Accept only a round this player has revealed, even if midnight passed on the comparison.
pub(crate) fn report(db: &Store, c: &Context, day: &str, turn: usize) -> Result<()> {
    let (dsp, user) = (&c.dsp.id, &c.acting.id);
    let guesses = SCORES.guesses(db, dsp, user, day)?;
    ensure(turn < guesses.len(), "invalid_input", 400)?;
    db.platform.exec(
        "INSERT INTO games_huey_reports(dsp_id,user_id,day,turn) VALUES (?,?,?,?) \
         ON CONFLICT DO NOTHING",
        rusqlite::params![dsp, user, day, turn as i64],
    )?;
    Ok(())
}

/// A demo player's five guesses, scored against the same palette as the visitor.
fn demo(db: &Store, &DemoDay { day, roll, .. }: &DemoDay<'_>) -> Result<Option<Finished>> {
    let colors = palette(db, day)?;
    let guesses: Vec<_> = colors
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let rgb = u32::from_str_radix(&c.hex, 16).expect("stored hex color");
            let offset = ((roll + 31 * i) % 128) as u32;
            format!("{:06X}", rgb ^ (offset * 0x010101))
        })
        .collect();
    let rounds = comparisons(&colors, &guesses)?;
    let points = rounds.iter().map(|round| i64::from(round.points)).sum();
    Ok(Some((guesses, points)))
}

#[cfg(test)]
#[path = "../../tests/backend/huey.rs"]
mod tests;
