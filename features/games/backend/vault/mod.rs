//! Each Pacific day has one combination across all DSPs. Only guesses and paid hints
//! advance a player's turn. A retry after a lost response cannot spend either twice.
mod hints;

use super::daily::{self, Game, Turn, day_before, short_name, today};
use crate::api::types::{Vault, VaultGuess, VaultStats};
use dispatch_core::{
    Error, Result,
    accounts::Context,
    db::{Store, n, s},
    ensure,
    foundation::crypto,
    server::http::Frame,
};
use hints::Hint;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const GAME: Frame = Frame {
    entry: "games.vault",
    title: "Vault",
    allows: &[],
};
const LIMIT: usize = 6;
const HINTS: usize = 3;
type Code = [u8; 4];
static CODES: LazyLock<Vec<Code>> = LazyLock::new(|| {
    (0..10000)
        .filter_map(|i| parse(&format!("{i:04}")))
        .collect()
});

fn parse(text: &str) -> Option<Code> {
    let bytes: Code = text.as_bytes().try_into().ok()?;
    bytes
        .iter()
        .enumerate()
        .all(|(i, d)| d.is_ascii_digit() && !bytes[..i].contains(d))
        .then(|| bytes.map(|d| d - b'0'))
}
fn digits(code: &Code) -> String {
    code.iter().map(|d| char::from(b'0' + d)).collect()
}

fn feedback(answer: &Code, guess: &Code) -> (usize, usize) {
    let placed = answer.iter().zip(guess).filter(|(a, g)| a == g).count();
    let common = guess.iter().filter(|d| answer.contains(d)).count();
    (placed, common - placed)
}

#[derive(Default, Serialize, Deserialize)]
struct Play {
    guesses: Vec<Code>,
    hints: Vec<Hint>,
}

impl Play {
    fn points(&self, answer: &Code) -> Option<usize> {
        if self.guesses.last() == Some(answer) {
            Some(
                11usize
                    .saturating_sub(self.guesses.len() + 2 * self.hints.len())
                    .max(1),
            )
        } else {
            (self.guesses.len() == LIMIT).then_some(0)
        }
    }
}

/// How many of its guesses a day kept as `play` has used, and how many it has.
pub(super) fn played(play: &str) -> Result<(usize, usize)> {
    let play: Play = serde_json::from_str(play)?;
    Ok((play.guesses.len(), LIMIT))
}

struct Puzzle {
    day: String,
    number: usize,
    answer: Code,
}

fn puzzle(db: &Store, day: String) -> Result<Puzzle> {
    let read = || {
        db.platform.one(
            "SELECT number,code FROM games_vault_days WHERE day=?",
            [&day],
        )
    };
    let row = match read()? {
        Some(row) => row,
        None => {
            let pick = u32::from_le_bytes(crypto::random()?) as usize % CODES.len();
            db.platform.exec(
                "INSERT INTO games_vault_days (day,code) VALUES (?,?) ON CONFLICT(day) DO NOTHING",
                params![day, digits(&CODES[pick])],
            )?;
            read()?.ok_or_else(|| Error::new("vault_missing", 500))?
        }
    };
    Ok(Puzzle {
        day,
        number: n(&row, "number") as usize,
        answer: parse(s(&row, "code")).ok_or_else(|| Error::new("vault_invalid", 500))?,
    })
}

pub enum Action<'a> {
    Guess(&'a str),
    Hint,
}

/// Use the same scoring and saved format for the fixture's synthetic players.
pub(super) fn demo_play(
    db: &Store,
    day: &str,
    count: usize,
    solved: bool,
) -> Result<(String, Option<i64>)> {
    let answer = puzzle(db, day.to_owned())?.answer;
    let mut play = Play::default();
    play.guesses.extend(
        CODES
            .iter()
            .copied()
            .filter(|code| *code != answer)
            .take(count - usize::from(solved)),
    );
    if solved {
        play.guesses.push(answer)
    }
    Ok((
        serde_json::to_string(&play)?,
        play.points(&answer).map(|points| points as i64),
    ))
}

/// The revision is the total number of accepted guesses and hints on the shown board.
pub fn board(db: &Store, c: &Context, action: Option<(&str, usize, Action<'_>)>) -> Result<Vault> {
    on(db, c, today()?, action)
}

fn on(
    db: &Store,
    c: &Context,
    day: String,
    action: Option<(&str, usize, Action<'_>)>,
) -> Result<Vault> {
    let Puzzle {
        day,
        number,
        answer,
    } = puzzle(db, day)?;
    let (dsp, user) = (&c.dsp.id, &c.acting.id);
    let before = Game::Vault.guesses(db, dsp, user, &day)?;
    let mut play: Play = match before.first() {
        Some(raw) => serde_json::from_str(raw)?,
        None => Play::default(),
    };
    if let Some((shown, turn, action)) = action {
        ensure(
            day == shown
                && turn == play.guesses.len() + play.hints.len()
                && play.points(&answer).is_none(),
            "vault_moved",
            409,
        )?;
        match action {
            Action::Guess(raw) => {
                let guess = parse(raw).ok_or_else(|| Error::new("invalid_code", 422))?;
                ensure(!play.guesses.contains(&guess), "already_tried", 422)?;
                play.guesses.push(guess);
            }
            Action::Hint => {
                ensure(play.hints.len() < HINTS, "no_hints", 422)?;
                let hint = hints::choose(&answer, &play.guesses, &play.hints)?
                    .ok_or_else(|| Error::new("one_code", 422))?;
                play.hints.push(hint);
            }
        }
        let kept = Game::Vault.keep_turn(
            db,
            &Turn {
                dsp,
                user,
                name: &short_name(c),
                ranked: !c.acting.platform_owner,
                day: &day,
                yesterday: &day_before(&day)?,
                before: &before,
                after: &[serde_json::to_string(&play)?],
                points: play.points(&answer).map(|n| n as i64),
            },
        )?;
        ensure(kept, "vault_moved", 409)?;
    }
    let points = play.points(&answer);
    let (streak, rank) = if points.is_some() {
        daily::placed(Game::Vault, db, c, &day)?
    } else {
        (
            Game::Vault
                .standing(db, dsp, user, &day_before(&day)?)?
                .streak,
            None,
        )
    };
    Ok(Vault {
        streak: streak as usize,
        rank,
        resets_at: daily::resets_at(&day)?,
        day,
        number,
        limit: LIMIT,
        hint_limit: HINTS,
        points,
        answer: points.map(|_| digits(&answer)),
        guesses: play
            .guesses
            .iter()
            .map(|g| {
                let (placed, misplaced) = feedback(&answer, g);
                VaultGuess {
                    code: digits(g),
                    placed,
                    misplaced,
                }
            })
            .collect(),
        hints: play.hints.iter().map(Hint::text).collect(),
        draft_key: crypto::sign(&db.key, &format!("games.vault.draft:{dsp}:{user}")),
    })
}

pub fn statistics(db: &Store, c: &Context) -> Result<VaultStats> {
    let (dsp, user) = (&c.dsp.id, &c.acting.id);
    let row = db
        .platform
        .one(
            "SELECT count(*) FILTER (WHERE points>0) AS opened, \
         count(*) FILTER (WHERE points>0 AND json_array_length(guesses,'$.hints')=0) AS clean, \
         min(json_array_length(guesses,'$.guesses')) FILTER (WHERE points>0) AS best, \
         coalesce(sum(json_array_length(guesses,'$.hints')),0) AS hints \
         FROM games_vault_plays WHERE dsp_id=? AND user_id=?",
            [dsp, user],
        )?
        .ok_or_else(|| Error::new("vault_missing", 500))?;
    let opened = n(&row, "opened") as usize;
    Ok(VaultStats {
        mine: Game::Vault.standing(db, dsp, user, &day_before(&today()?)?)?,
        opened,
        without_hints: n(&row, "clean") as usize,
        best: (opened > 0).then(|| n(&row, "best") as usize),
        hints: n(&row, "hints") as usize,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/vault.rs"]
mod tests;
