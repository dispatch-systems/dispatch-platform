//! What a development or preview DSP shows of its games: four made-up players with a week of days
//! behind them, so each leaderboard has every DSP's players on it, streaks and ties among them.
use super::{
    categories,
    daily::{Game, Turn, day_before, today},
    huey, pin_city, slice, vault,
    wordy::{EXHAUSTED, GUESSES, answer, points},
};
use dispatch_core::{Result, db::Store, foundation::crypto};

/// The players a demo may have, as the leaderboard names them. A DSP has four of them in a row.
const NAMES: [&str; 12] = [
    "Maria G.", "Devon R.", "Priya S.", "Andre T.", "Lena K.", "Sam W.", "Noor A.", "Luis M.",
    "Tasha B.", "Owen C.", "Mei L.", "Jonas P.",
];
const PLAYERS: usize = 4;
/// How many days back their play goes, today among them.
const DAYS: usize = 8;
/// How a day may go: the guess it is solved on, or `GUESSES` wrong ones, or not played at all.
const DAY: [Option<(usize, bool)>; 8] = [
    Some((3, true)),
    Some((4, true)),
    Some((4, true)),
    Some((5, true)),
    Some((3, true)),
    Some((6, true)),
    Some((GUESSES, false)),
    None,
];

/// Gives the DSP its players and their days up to today, each day going as the DSP, the
/// player and the date make it, so a demo made afresh on a day reads the same. Never on
/// Production, where the leaderboard is real players' alone.
pub(crate) fn demo(db: &Store, dsp: &str, _timezone: &str) -> Result<()> {
    if db.config.environment.is_production() {
        return Ok(());
    }
    let roll = |of: &str| usize::from(crypto::hmac(dsp.as_bytes(), of)[0]);
    let mut days = Vec::with_capacity(DAYS);
    let mut day = today()?;
    for _ in 0..DAYS {
        let before = day_before(&day)?;
        days.push(std::mem::replace(&mut day, before));
    }
    days.reverse();
    let first = roll("players");
    for player in 0..PLAYERS {
        let name = NAMES[(first + player) % NAMES.len()];
        for day in &days {
            let Some((guesses, solved)) = DAY[roll(&format!("{player} {day}")) % DAY.len()] else {
                continue;
            };
            let user = format!("demo_{player}");
            let yesterday = day_before(day)?;
            let (colors, total) =
                huey::demo_palette(db, day, roll(&format!("huey {player} {day}")))?;
            Game::Huey.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &colors,
                    points: Some(total),
                },
            )?;
            let (play, score) = vault::demo_play(db, day, guesses, solved)?;
            Game::Vault.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &[play],
                    points: score,
                },
            )?;
            let (play, score) = categories::demo_play(if solved { guesses - 3 } else { 4 })?;
            Game::Categories.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &[play],
                    points: score,
                },
            )?;
            let (cuts, total) = slice::demo_play(db, day, roll(&format!("slice {player} {day}")))?;
            Game::Slice.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &cuts,
                    points: Some(total),
                },
            )?;
            let (pins, total) =
                pin_city::demo_play(db, day, roll(&format!("pin_city {player} {day}")))?;
            Game::PinCity.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &pins,
                    points: Some(total),
                },
            )?;
            // Running out of daily answers must not interrupt setup of the demo DSP.
            let word = match answer(db, day) {
                Ok(word) => word,
                Err(error) if error.is(EXHAUSTED) => continue,
                Err(error) => return Err(error),
            };
            // Every guess before the last is a word that isn't the day's: which, nobody sees.
            let mut after =
                vec![if word == "other" { "words" } else { "other" }.to_owned(); guesses];
            if solved {
                after[guesses - 1] = word;
            }
            Game::Wordy.keep_turn(
                db,
                &Turn {
                    dsp,
                    user: &user,
                    name,
                    ranked: true,
                    day,
                    yesterday: &yesterday,
                    before: &[],
                    after: &after,
                    points: Some(if solved { points(guesses) } else { 0 }),
                },
            )?;
        }
    }
    Ok(())
}
