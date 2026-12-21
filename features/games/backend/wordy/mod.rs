//! Wordy: each day a DSP's members guess one five-letter word in six guesses, the same word
//! for all of them and at every DSP. The word stays on the server until a member's day is over.
//! A day solved scores by its guesses, days solved in a row make a streak, and a leaderboard
//! ranks every DSP's players.
pub(crate) mod demo;
pub(crate) mod storage;

use crate::api::types::{Wordy, WordyGuess, WordyLeaderboard, WordyMark, WordyOutcome, WordyRank};
use dispatch_core::{
    Error, Result,
    accounts::Context,
    db::Store,
    ensure,
    foundation::{clock, crypto},
    server::http::Frame,
};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
use storage::{Ranking, Turn, WordyStore};

pub const GAME: Frame = Frame {
    entry: "games.wordy",
    title: "Wordy",
    allows: &[],
};

/// How many guesses a day has.
pub(crate) const GUESSES: usize = 6;

/// Where Wordy's day turns, at midnight, for every DSP wherever it is.
const ZONE: &str = "America/Los_Angeles";

/// The days a leaderboard counts.
#[derive(Clone, Copy)]
pub(crate) enum Period {
    Today,
    Month,
    AllTime,
}

/// The words a day's word is picked from, and every word a guess may be: SCOWL's, as
/// `tooling/wordy-lists.ts` writes them.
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

/// Picks `day`'s word from the words the fewest days have had, so none comes again until
/// every word has, and keeps it. It is picked with the server's key, so the list and the date
/// alone tell no one what it is. Nothing is kept when the day has a word, or when another
/// day's pick took this one meanwhile.
fn pick(db: &Store, day: &str) -> Result<()> {
    let used = db.wordy_words_used()?;
    let days = |word: &str| used.get(word).copied().unwrap_or(0);
    let fewest = ANSWERS.iter().map(|word| days(word)).min().unwrap_or(0);
    let fresh: Vec<&str> = ANSWERS
        .iter()
        .copied()
        .filter(|word| days(word) == fewest)
        .collect();
    let picked = crypto::hmac(&db.key, &format!("games.wordy:{day}"));
    let index = picked
        .iter()
        .take(8)
        .fold(0u64, |index, byte| index << 8 | u64::from(*byte));
    let word = fresh[(index % fresh.len() as u64) as usize];
    db.keep_wordy_word(day, word, fewest)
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

/// Wordy's day now, YYYY-MM-DD.
fn today() -> Result<String> {
    Ok(clock::today(&clock::zone(ZONE)?).to_string())
}

/// The day before `day`, both written YYYY-MM-DD.
fn day_before(day: &str) -> Result<String> {
    let before = clock::date(day)?.yesterday();
    Ok(before
        .map_err(|_| Error::new("invalid_date", 400))?
        .to_string())
}

/// What a day solved in `guesses` scores: six for the first guess, down to one for the last.
fn points(guesses: usize) -> i64 {
    (GUESSES + 1 - guesses) as i64
}

/// The member as every DSP's players see them: their first name and last initial.
fn short_name(c: &Context) -> String {
    let user = &c.acting;
    match user.last_name.trim().chars().next() {
        Some(initial) => format!("{} {initial}.", user.first_name.trim()),
        None => user.first_name.trim().to_owned(),
    }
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
    let guessed = db.wordy_guesses(&c.dsp.id, &c.acting.id, &day)?;
    played(db, day, guessed)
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
/// its first guess, and scores once it is over. A platform owner looking into a DSP plays
/// unranked: their account is not one of its people.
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
    let kept = db.keep_wordy_turn(&Turn {
        dsp: &c.dsp.id,
        user: &c.acting.id,
        name: &short_name(c),
        ranked: !c.acting.platform_owner,
        day: &now.day,
        yesterday: &day_before(&now.day)?,
        before: &before,
        after: &after,
        points: match now.outcome {
            WordyOutcome::Playing => None,
            WordyOutcome::Solved => Some(points(after.len())),
            WordyOutcome::Missed => Some(0),
        },
    })?;
    ensure(kept, "wordy_moved", 409)?;
    Ok(now)
}

/// The member's standing, and the players `period` ranks: every DSP's, or their own DSP's
/// alone when `own`.
pub(crate) fn leaderboard(
    db: &Store,
    c: &Context,
    period: Period,
    own: bool,
) -> Result<WordyLeaderboard> {
    standings(db, c, &today()?, period, own)
}

/// The leaderboard as it stands on `day`.
fn standings(
    db: &Store,
    c: &Context,
    day: &str,
    period: Period,
    own: bool,
) -> Result<WordyLeaderboard> {
    let (month, yesterday) = (&day[..7], day_before(day)?);
    let (first, last) = (format!("{month}-01"), format!("{month}-31"));
    // The caller's own DSP has already admitted them. Across DSPs, exclude an inactive
    // DSP or one that switched Games off before assigning ranks and cutting the list.
    let mut codes = HashMap::new();
    if own {
        codes.insert(c.dsp.id.clone(), c.dsp.code.clone().unwrap_or_default());
    } else {
        for dsp in db.served_dsps()? {
            if db
                .stored_features(&dsp)?
                .features()
                .iter()
                .any(|id| id == "games")
            {
                codes.insert(dsp.id, dsp.code.unwrap_or_default());
            }
        }
    }
    let ranked = db.wordy_ranked(&Ranking {
        days: match period {
            Period::Today => Some((day, day)),
            Period::Month => Some((&first, &last)),
            Period::AllTime => None,
        },
        over: matches!(period, Period::Today),
        within: &codes,
        yesterday: &yesterday,
        dsp: &c.dsp.id,
        user: &c.acting.id,
    })?;
    let mut rows = Vec::with_capacity(ranked.len());
    for player in ranked {
        let dsp = codes[&player.dsp].clone();
        rows.push(WordyRank {
            you: player.dsp == c.dsp.id && player.user == c.acting.id,
            rank: player.rank,
            name: player.name,
            dsp,
            points: player.points,
            streak: player.streak,
        });
    }
    Ok(WordyLeaderboard {
        mine: db.wordy_standing(&c.dsp.id, &c.acting.id, &yesterday)?,
        rows,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/wordy.rs"]
mod tests;
