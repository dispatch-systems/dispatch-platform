//! Wordy: each day a DSP's members guess one five-letter word, the same for all of them,
//! in six guesses. The word stays on the server until a member's day is over.
pub(crate) mod storage;

use crate::api::types::{Wordy, WordyGuess, WordyMark, WordyOutcome};
use dispatch_core::{
    Error, Result,
    accounts::Context,
    db::Store,
    ensure,
    foundation::{clock, crypto},
    server::http::Frame,
};
use std::{collections::HashSet, sync::LazyLock};
use storage::WordyStore;

pub const GAME: Frame = Frame {
    entry: "games.wordy",
    title: "Wordy",
    allows: &[],
};

/// How many guesses a day has.
pub(crate) const GUESSES: usize = 6;

/// The words a day's word is picked from, and every word a guess may be: SCOWL's, as
/// `tooling/wordy-lists.ts` writes them.
static ANSWERS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| include_str!("answers.txt").lines().collect());
static WORDS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| include_str!("guesses.txt").lines().collect());

/// The DSP's word on `day`: picked with the server's key, so the list and the date alone
/// tell no one what it is.
fn answer(key: &[u8], dsp: &str, day: &str) -> &'static str {
    let picked = crypto::hmac(key, &format!("games.wordy:{dsp}:{day}"));
    let index = picked
        .iter()
        .take(8)
        .fold(0u64, |index, byte| index << 8 | u64::from(*byte));
    ANSWERS[(index % ANSWERS.len() as u64) as usize]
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

/// Today where the DSP is, YYYY-MM-DD.
fn today(c: &Context) -> Result<String> {
    Ok(clock::today(&clock::zone(&c.dsp.timezone)?).to_string())
}

/// The member's day as `guessed` leaves it: each guess marked, and the word once it's over.
fn played(db: &Store, c: &Context, day: String, guessed: Vec<String>) -> Wordy {
    let answer = answer(&db.key, &c.dsp.id, &day);
    let outcome = if guessed.iter().any(|guess| guess == answer) {
        WordyOutcome::Solved
    } else if guessed.len() >= GUESSES {
        WordyOutcome::Missed
    } else {
        WordyOutcome::Playing
    };
    Wordy {
        day,
        limit: GUESSES,
        guesses: guessed
            .into_iter()
            .map(|word| WordyGuess {
                marks: marks(answer, &word),
                word,
            })
            .collect(),
        answer: (outcome != WordyOutcome::Playing).then(|| answer.to_owned()),
        outcome,
    }
}

/// The member's day so far.
pub(crate) fn day(db: &Store, c: &Context) -> Result<Wordy> {
    let day = today(c)?;
    let guessed = db.wordy_guesses(&c.dsp.id, &c.auth.user.id, &day)?;
    Ok(played(db, c, day, guessed))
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
    let word = word.to_ascii_lowercase();
    ensure(WORDS.contains(word.as_str()), "not_a_word", 422)?;
    let so_far = day(db, c)?;
    if so_far.outcome != WordyOutcome::Playing {
        return Err(Error::new("wordy_over", 409));
    }
    ensure(
        so_far.day == shown && so_far.guesses.len() == turn,
        "wordy_moved",
        409,
    )?;
    let before: Vec<String> = so_far.guesses.into_iter().map(|guess| guess.word).collect();
    let mut guessed = before.clone();
    guessed.push(word);
    let kept = db.keep_wordy_guesses(&c.dsp.id, &c.auth.user.id, &so_far.day, &before, &guessed)?;
    ensure(kept, "wordy_moved", 409)?;
    Ok(played(db, c, so_far.day, guessed))
}

#[cfg(test)]
#[path = "../../tests/backend/wordy.rs"]
mod tests;
