//! What a development or preview DSP shows of its games: four made-up players with a week of days
//! behind them, so each leaderboard has every DSP's players on it, streaks and ties among them.
use super::{
    dailies,
    daily::{DemoDay, Turn, day_before, today},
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
/// How a day may go: the guess of six it is solved on, or six wrong ones, or not played at all.
const DAY: [Option<(usize, bool)>; 8] = [
    Some((3, true)),
    Some((4, true)),
    Some((4, true)),
    Some((5, true)),
    Some((3, true)),
    Some((6, true)),
    Some((6, false)),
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
            for game in dailies() {
                let played = (game.demo)(
                    db,
                    &DemoDay {
                        day,
                        guesses,
                        solved,
                        roll: roll(&format!("{} {player} {day}", game.name)),
                    },
                )?;
                let Some((turns, points)) = played else {
                    continue;
                };
                game.keep_turn(
                    db,
                    &Turn {
                        dsp,
                        user: &user,
                        name,
                        ranked: true,
                        day,
                        yesterday: &yesterday,
                        before: &[],
                        after: &turns,
                        points: Some(points),
                    },
                )?;
            }
        }
    }
    Ok(())
}
