//! Daily Word: each day a DSP's members guess one five-letter word, the same for all of them,
//! in six guesses. The word stays on the server until a member's day is over.
pub(crate) mod storage;

use crate::api::types::{DailyWord, DailyWordGuess, DailyWordMark, DailyWordOutcome};
use dispatch_core::{
    Error, Result,
    accounts::Context,
    db::Store,
    ensure,
    foundation::{clock, crypto},
    server::http::Frame,
};
use std::{collections::HashSet, sync::LazyLock};
use storage::DailyWordStore;

pub const GAME: Frame = Frame {
    entry: "games.daily_word",
    title: "Daily Word",
    allows: &[],
};

/// How many guesses a day has.
const GUESSES: usize = 6;

/// The words a day's word is picked from, and every word a guess may be: SCOWL's, as
/// `tooling/daily-word-lists.ts` writes them.
static ANSWERS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| include_str!("answers.txt").lines().collect());
static WORDS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| include_str!("guesses.txt").lines().collect());

/// The DSP's word on `day`: picked with the server's key, so the list and the date alone
/// tell no one what it is.
fn answer(key: &[u8], dsp: &str, day: &str) -> &'static str {
    let picked = crypto::hmac(key, &format!("games.daily_word:{dsp}:{day}"));
    let index = picked
        .iter()
        .take(8)
        .fold(0u64, |index, byte| index << 8 | u64::from(*byte));
    ANSWERS[(index % ANSWERS.len() as u64) as usize]
}

/// How `guess` compares with `answer`, letter by letter. A letter the answer holds once is
/// marked once: in its place first, then elsewhere from the left.
fn marks(answer: &str, guess: &str) -> Vec<DailyWordMark> {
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
                DailyWordMark::Right
            } else if let Some(at) = left.iter().position(|letter| letter == g) {
                left.swap_remove(at);
                DailyWordMark::Elsewhere
            } else {
                DailyWordMark::Absent
            }
        })
        .collect()
}

/// Today where the DSP is, YYYY-MM-DD.
fn today(c: &Context) -> Result<String> {
    Ok(clock::today(&clock::zone(&c.dsp.timezone)?).to_string())
}

/// The member's day as `guessed` leaves it: each guess marked, and the word once it's over.
fn played(db: &Store, c: &Context, day: String, guessed: Vec<String>) -> DailyWord {
    let answer = answer(&db.key, &c.dsp.id, &day);
    let outcome = if guessed.iter().any(|guess| guess == answer) {
        DailyWordOutcome::Solved
    } else if guessed.len() >= GUESSES {
        DailyWordOutcome::Missed
    } else {
        DailyWordOutcome::Playing
    };
    DailyWord {
        day,
        limit: GUESSES,
        guesses: guessed
            .into_iter()
            .map(|word| DailyWordGuess {
                marks: marks(answer, &word),
                word,
            })
            .collect(),
        answer: (outcome != DailyWordOutcome::Playing).then(|| answer.to_owned()),
        outcome,
    }
}

/// The member's day so far.
pub(crate) fn day(db: &Store, c: &Context) -> Result<DailyWord> {
    let day = today(c)?;
    let guessed = db.daily_word_guesses(&c.dsp.id, &c.auth.user.id, &day)?;
    Ok(played(db, c, day, guessed))
}

/// The member's day with `word` guessed: refused when it isn't a word, or the day is over.
pub(crate) fn guess(db: &Store, c: &Context, word: &str) -> Result<DailyWord> {
    let word = word.to_ascii_lowercase();
    ensure(WORDS.contains(word.as_str()), "not_a_word", 422)?;
    let so_far = day(db, c)?;
    if so_far.outcome != DailyWordOutcome::Playing {
        return Err(Error::new("daily_word_over", 409));
    }
    let mut guessed: Vec<String> = so_far.guesses.into_iter().map(|guess| guess.word).collect();
    guessed.push(word);
    db.keep_daily_word_guesses(&c.dsp.id, &c.auth.user.id, &so_far.day, &guessed)?;
    Ok(played(db, c, so_far.day, guessed))
}

#[cfg(test)]
#[path = "../../tests/backend/daily_word.rs"]
mod tests;
