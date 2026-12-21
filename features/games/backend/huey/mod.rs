//! Huey: build a daily palette one named shade at a time.
mod color;
mod palette;

use super::daily::{self, Game::Huey as SCORES, Turn, day_before, short_name, today};
use crate::api::types::{Huey, HueyResult, HueyRound};
use dispatch_core::{
    Result,
    accounts::Context,
    db::{Store, n},
    ensure,
    server::http::Frame,
};
use palette::{Shade, palette};

pub const GAME: Frame = Frame {
    entry: "games.huey",
    title: "Huey",
    allows: &[],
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
        let scores = daily::standings(SCORES, db, c, &day, daily::Period::Today, true)?;
        Some(HueyResult {
            streak: scores.mine.streak,
            rank: scores.rows.iter().find(|row| row.you).map(|row| row.rank),
        })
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
            points,
        },
    )?;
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

/// A preview player's five guesses, scored against the same palette as the visitor.
pub(super) fn demo_palette(db: &Store, day: &str, roll: usize) -> Result<(Vec<String>, i64)> {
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
    Ok((
        guesses,
        rounds.iter().map(|round| i64::from(round.points)).sum(),
    ))
}

#[cfg(test)]
#[path = "../../tests/backend/huey.rs"]
mod tests;
