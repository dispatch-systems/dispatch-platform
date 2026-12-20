//! Wordy's rules, against a real store in a temporary directory.
use super::*;
use WordyMark::{Absent, Elsewhere, Right};
use dispatch_core::{accounts::Auth, db::s, server::operations, testing};

/// A preview platform's first DSP, every feature on, and its owner playing.
fn ready() -> (tempfile::TempDir, Store, Context) {
    testing::install(&[], &[&crate::FEATURE]);
    let (root, store) = testing::store();
    let bootstrap = operations::bootstrap(
        &store,
        "games@example.test",
        "Glenn",
        "Player",
        "test-password-long",
    )
    .unwrap();
    let auth = Auth {
        user: serde_json::from_value(bootstrap["owner"].clone()).unwrap(),
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
        site: dispatch_core::foundation::config::Site::Admin,
        scope: None,
    };
    let c = store
        .context(&auth, s(&bootstrap["dsp"], "id"), "games.play")
        .unwrap();
    (root, store, c)
}

/// `word` guessed on the board as the member's page shows it now.
fn play(store: &Store, c: &Context, word: &str) -> Result<Wordy> {
    let shown = day(store, c)?;
    guess(store, c, word, &shown.day, shown.guesses.len())
}

/// A word a guess may be that isn't `answer`, and another for each further `nth`.
fn wrong(answer: &str, nth: usize) -> &'static str {
    ANSWERS
        .iter()
        .filter(|word| **word != answer)
        .nth(nth)
        .unwrap()
}

#[test]
fn a_repeated_letter_is_marked_as_often_as_the_word_holds_it() {
    for (answer, guess, expected) in [
        ("crane", "crane", [Right, Right, Right, Right, Right]),
        (
            "crane",
            "nacre",
            [Elsewhere, Elsewhere, Elsewhere, Elsewhere, Right],
        ),
        ("crane", "moist", [Absent, Absent, Absent, Absent, Absent]),
        // One `e` in the word: the one in its place takes it, and the others are not in it.
        ("crane", "eerie", [Absent, Absent, Elsewhere, Absent, Right]),
        // Two `l`s guessed, one held: the first is elsewhere, the second not in it.
        (
            "slate",
            "hello",
            [Absent, Elsewhere, Elsewhere, Absent, Absent],
        ),
        // Two held, two guessed, neither in its place.
        (
            "llama",
            "hello",
            [Absent, Absent, Elsewhere, Elsewhere, Absent],
        ),
    ] {
        assert_eq!(marks(answer, guess), expected, "{guess} against {answer}");
    }
}

#[test]
fn every_word_a_day_may_pick_is_a_word_a_guess_may_be() {
    assert!(ANSWERS.len() > 4000);
    for word in ANSWERS.iter() {
        assert!(WORDS.contains(word), "{word} could never be guessed");
        assert!(
            word.len() == 5 && word.bytes().all(|letter| letter.is_ascii_lowercase()),
            "{word} is not five letters"
        );
    }
}

#[test]
fn every_day_takes_a_word_opened_or_not_and_none_comes_again_until_every_word_has() {
    let (_root, store, _c) = ready();
    let first = clock::date("2000-01-01").unwrap();
    let days: Vec<String> = std::iter::successors(Some(first), |day| day.tomorrow().ok())
        .map(|day| day.to_string())
        .take(ANSWERS.len() + 6)
        .collect();
    // Every word but three has had its day.
    let (had, left) = ANSWERS.split_at(ANSWERS.len() - 3);
    let (past, next) = days.split_at(had.len());
    store
        .platform
        .transaction(|| {
            had.iter()
                .zip(past)
                .try_for_each(|(word, day)| store.keep_wordy_word(day, word, 0))
        })
        .unwrap();

    // The third day since is the first anyone opens: the two nobody opened took words too.
    let third = answer(&store, &next[2]).unwrap();
    let skipped = [&next[0], &next[1]].map(|day| store.wordy_word(day).unwrap().unwrap());
    let mut took = [skipped[0].as_str(), skipped[1].as_str(), third.as_str()];
    took.sort_unstable();
    assert_eq!(took, left, "the three days took the three words left");
    // A day asked again has the word it was given.
    assert_eq!(answer(&store, &next[1]).unwrap(), skipped[1]);

    // With every word used, the list starts over: again no word twice until all have come twice.
    let again = answer(&store, &next[3]).unwrap();
    assert!(ANSWERS.contains(&again.as_str()));
    assert_ne!(answer(&store, &next[4]).unwrap(), again);

    // A pick that read the days before another day's took its word is not kept, nor is a
    // second word for a day that has one.
    store.keep_wordy_word(&next[5], &again, 1).unwrap();
    assert_eq!(store.wordy_word(&next[5]).unwrap(), None);
    store.keep_wordy_word(&next[3], left[0], 1).unwrap();
    assert_eq!(store.wordy_word(&next[3]).unwrap(), Some(again));
}

#[test]
fn a_day_ends_when_its_word_is_guessed_and_shows_the_word_only_then() {
    let (_root, store, c) = ready();
    let start = day(&store, &c).unwrap();
    assert_eq!(start.outcome, WordyOutcome::Playing);
    assert!(start.guesses.is_empty() && start.answer.is_none());
    let word = &answer(&store, &start.day).unwrap();

    // What isn't a word is refused, and takes no guess.
    assert_eq!(play(&store, &c, "zzzzz").unwrap_err().code, "not_a_word");
    let missed = play(&store, &c, &wrong(word, 0).to_uppercase()).unwrap();
    assert_eq!(missed.guesses.len(), 1);
    assert_eq!(missed.guesses[0].word, wrong(word, 0));
    assert_eq!(missed.outcome, WordyOutcome::Playing);
    assert!(missed.answer.is_none());

    let solved = play(&store, &c, word).unwrap();
    assert_eq!(solved.outcome, WordyOutcome::Solved);
    assert_eq!(solved.answer.as_ref(), Some(word));
    assert_eq!(solved.guesses[1].marks, [Right; 5]);
    // The day is kept as it ended, and takes no more guesses.
    assert_eq!(day(&store, &c).unwrap().guesses.len(), 2);
    assert_eq!(
        play(&store, &c, wrong(word, 1)).unwrap_err().code,
        "wordy_over"
    );
}

#[test]
fn a_guess_from_a_board_that_is_behind_takes_no_guess() {
    let (_root, store, c) = ready();
    let today = day(&store, &c).unwrap().day;
    let word = &answer(&store, &today).unwrap();
    play(&store, &c, wrong(word, 0)).unwrap();
    let kept = || store.wordy_guesses(&c.dsp.id, &c.auth.user.id, &today);

    // Sent again from a board that never showed the first guess: its answer was lost, or
    // another tab made it.
    let again = guess(&store, &c, wrong(word, 0), &today, 0).unwrap_err();
    assert_eq!((again.code.as_str(), again.status), ("wordy_moved", 409));
    // Typed on yesterday's board, left open past midnight.
    let stale = guess(&store, &c, wrong(word, 1), "2000-01-01", 1).unwrap_err();
    assert_eq!(stale.code, "wordy_moved");
    assert_eq!(kept().unwrap(), [wrong(word, 0)]);

    // Two guesses that both read the day before either was kept: the second is not kept.
    let first = [wrong(word, 0).to_owned()];
    let raced = [first[0].clone(), wrong(word, 2).to_owned()];
    let late = store
        .keep_wordy_guesses(&c.dsp.id, &c.auth.user.id, &today, &[], &raced)
        .unwrap();
    assert!(!late);
    assert_eq!(kept().unwrap(), first);
}

#[test]
fn six_wrong_guesses_end_the_day_and_another_dsp_has_a_day_of_its_own() {
    let (_root, store, c) = ready();
    let today = day(&store, &c).unwrap().day;
    let word = &answer(&store, &today).unwrap();
    for nth in 0..5 {
        let played = play(&store, &c, wrong(word, nth)).unwrap();
        assert_eq!(played.outcome, WordyOutcome::Playing);
    }
    let last = play(&store, &c, wrong(word, 5)).unwrap();
    assert_eq!(last.outcome, WordyOutcome::Missed);
    assert_eq!(last.answer.as_ref(), Some(word));

    let other = store
        .new_dsp("Other DSP", "UTC", &c.auth.user.id, false)
        .unwrap()
        .id;
    let theirs = store
        .wordy_guesses(&other, &c.auth.user.id, &today)
        .unwrap();
    assert!(theirs.is_empty());
}
