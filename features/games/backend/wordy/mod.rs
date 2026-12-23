//! Wordy: each day a DSP's members guess one five-letter word in six guesses, the same word
//! for all of them and at every DSP. The word stays on the server until a member's day is over.
//! A day solved scores by its guesses, days completed in a row make a streak, and a leaderboard
//! ranks every DSP's players.
pub(crate) mod storage;

use super::{
    Game,
    daily::{self, Daily, DemoDay, Finished, Legacy, today},
};
use crate::api::types::{Wordy, WordyGuess, WordyMark, WordyOutcome, WordyResult};
use dispatch_core::{
    Code, Error, Result,
    accounts::Context,
    db::Store,
    ensure,
    foundation::{clock, crypto},
    server::http::Frame,
};
use std::{collections::HashSet, sync::LazyLock};
use storage::WordyStore;

pub(crate) static GAME: Game = Game {
    page: Frame {
        entry: "games.wordy",
        title: "Wordy",
        allows: &[],
    },
    daily: Some(&SCORES),
};
pub(crate) static SCORES: Daily = Daily {
    name: "wordy",
    played: |turns| Ok((turns.len(), GUESSES)),
    demo,
    legacy: Some(Legacy {
        streak: storage::STREAK,
        standing: storage::STANDING,
    }),
};

/// How many guesses a day has.
pub(crate) const GUESSES: usize = 6;
const EXHAUSTED: Code = Code::new("wordy_exhausted");

/// Only reviewed answers enter the draw. The broader guess dictionary includes retired words.
static ANSWERS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| include_str!("answers.txt").lines().collect());
static WORDS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| include_str!("guesses.txt").lines().collect());

/// Every DSP's word on `day`, kept once picked. Every day takes a word, opened or not: the
/// days since the last that has one are given theirs first, in order.
fn answer(db: &Store, day: &str) -> Result<String> {
    loop {
        if let Some(word) = db.wordy_word(day)? {
            return Ok(word);
        }
        match db.wordy_day_before(day)? {
            Some(last) => pick(db, &day_after(&last)?)?,
            None => pick(db, day)?,
        }
    }
}

/// The day after `day`, both written YYYY-MM-DD.
fn day_after(day: &str) -> Result<String> {
    let next = clock::date(day)?.tomorrow();
    Ok(next
        .map_err(|_| Error::new("invalid_date", 400))?
        .to_string())
}

/// Pick only unused answers. Keep the draw private and let the caller re-read
/// the assignment if another request claimed the day or word in the meantime.
fn pick(db: &Store, day: &str) -> Result<()> {
    let used = db.wordy_words_used()?;
    let fresh: Vec<&str> = ANSWERS
        .iter()
        .copied()
        .filter(|word| !used.contains(*word))
        .collect();
    if fresh.is_empty() {
        // Another request may have assigned the last word to this very day.
        return ensure(db.wordy_word(day)?.is_some(), EXHAUSTED.as_str(), 503);
    }
    let picked = crypto::hmac(&db.key, &format!("games.wordy:{day}"));
    let index = picked
        .iter()
        .take(8)
        .fold(0u64, |index, byte| index << 8 | u64::from(*byte));
    let word = fresh[(index % fresh.len() as u64) as usize];
    db.keep_wordy_word(day, word)
}

/// How `guess` compares with `answer`, letter by letter. A letter the answer holds once is
/// marked once: in its place first, then elsewhere from the left.
fn marks(answer: &str, guess: &str) -> Vec<WordyMark> {
    let (answer, guess) = (answer.as_bytes(), guess.as_bytes());
    let mut left: Vec<u8> = answer
        .iter()
        .zip(guess)
        .filter(|(a, g)| a != g)
        .map(|(a, _)| *a)
        .collect();
    guess
        .iter()
        .zip(answer)
        .map(|(g, a)| {
            if g == a {
                WordyMark::Right
            } else if let Some(at) = left.iter().position(|letter| letter == g) {
                left.swap_remove(at);
                WordyMark::Elsewhere
            } else {
                WordyMark::Absent
            }
        })
        .collect()
}

/// What a day solved in `guesses` scores: six for the first guess, down to one for the last.
fn points(guesses: usize) -> i64 {
    (GUESSES + 1 - guesses) as i64
}

/// The member's day as `guessed` leaves it: each guess marked, and the word once it's over.
fn played(db: &Store, day: String, guessed: Vec<String>) -> Result<Wordy> {
    let answer = answer(db, &day)?;
    let outcome = if guessed.contains(&answer) {
        WordyOutcome::Solved
    } else if guessed.len() >= GUESSES {
        WordyOutcome::Missed
    } else {
        WordyOutcome::Playing
    };
    Ok(Wordy {
        number: db.wordy_number(&day)?,
        resets_at: daily::resets_at(&day)?,
        result: None,
        day,
        limit: GUESSES,
        guesses: guessed
            .into_iter()
            .map(|word| WordyGuess {
                marks: marks(&answer, &word),
                word,
            })
            .collect(),
        answer: (outcome != WordyOutcome::Playing).then_some(answer),
        outcome,
    })
}

/// The member's day so far.
pub(crate) fn day(db: &Store, c: &Context) -> Result<Wordy> {
    on(db, c, today()?)
}

/// The member's `day` so far.
fn on(db: &Store, c: &Context, day: String) -> Result<Wordy> {
    let guessed = SCORES.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
    with_result(db, c, played(db, day, guessed)?)
}

/// Use the same standings and tie rules as Today / My DSP, after a final turn is saved.
fn with_result(db: &Store, c: &Context, mut board: Wordy) -> Result<Wordy> {
    if board.outcome != WordyOutcome::Playing {
        let (streak, rank) = daily::placed(&SCORES, db, c, &board.day)?;
        board.result = Some(WordyResult {
            points: if board.outcome == WordyOutcome::Solved {
                points(board.guesses.len())
            } else {
                0
            },
            streak,
            rank,
        });
    }
    Ok(board)
}

/// The member's day with `word` guessed on the board they see: `shown`, its day, and `turn`,
/// how many guesses it holds. Refused, taking no guess, when it isn't a word, when the day is
/// over, or when the board is behind the day as kept: yesterday's, or one that another tab or
/// a lost answer has moved on.
pub(crate) fn guess(
    db: &Store,
    c: &Context,
    word: &str,
    shown: &str,
    turn: usize,
) -> Result<Wordy> {
    play(db, c, today()?, word, shown, turn)
}

/// The member's `day` with `word` guessed, as `guess` has it. The day counts as played from
/// its first guess, and scores once it is over.
fn play(
    db: &Store,
    c: &Context,
    day: String,
    word: &str,
    shown: &str,
    turn: usize,
) -> Result<Wordy> {
    let word = word.to_ascii_lowercase();
    ensure(WORDS.contains(word.as_str()), "not_a_word", 422)?;
    let so_far = on(db, c, day)?;
    if so_far.outcome != WordyOutcome::Playing {
        return Err(Error::new("wordy_over", 409));
    }
    ensure(
        so_far.day == shown && so_far.guesses.len() == turn,
        "wordy_moved",
        409,
    )?;
    let before: Vec<String> = so_far.guesses.into_iter().map(|guess| guess.word).collect();
    let mut after = before.clone();
    after.push(word);
    let now = played(db, so_far.day, after.clone())?;
    let points = match now.outcome {
        WordyOutcome::Playing => None,
        WordyOutcome::Solved => Some(points(after.len())),
        WordyOutcome::Missed => Some(0),
    };
    let kept = daily::keep(&SCORES, db, c, &now.day, &before, &after, points)?;
    ensure(kept, "wordy_moved", 409)?;
    with_result(db, c, now)
}

/// A demo player's guesses, each before the last a word that isn't the day's: which, nobody sees.
/// Running out of answers must not interrupt the demo.
fn demo(db: &Store, on: &DemoDay<'_>) -> Result<Option<Finished>> {
    let word = match answer(db, on.day) {
        Ok(word) => word,
        Err(error) if error.is(EXHAUSTED) => return Ok(None),
        Err(error) => return Err(error),
    };
    let wrong = if word == "other" { "words" } else { "other" };
    let mut guesses = vec![wrong.to_owned(); on.guesses];
    if !on.solved {
        return Ok(Some((guesses, 0)));
    }
    guesses[on.guesses - 1] = word;
    Ok(Some((guesses, points(on.guesses))))
}

#[cfg(test)]
#[path = "../../tests/backend/wordy.rs"]
mod tests;
