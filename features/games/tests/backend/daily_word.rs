//! Daily Word's rules, against a real store in a temporary directory.
use super::*;
use DailyWordMark::{Absent, Elsewhere, Right};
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
fn a_day_ends_when_its_word_is_guessed_and_shows_the_word_only_then() {
    let (_root, store, c) = ready();
    let start = day(&store, &c).unwrap();
    assert_eq!(start.outcome, DailyWordOutcome::Playing);
    assert!(start.guesses.is_empty() && start.answer.is_none());
    let word = answer(&store.key, &c.dsp.id, &start.day);

    // What isn't a word is refused, and takes no guess.
    assert_eq!(guess(&store, &c, "zzzzz").unwrap_err().code, "not_a_word");
    let missed = guess(&store, &c, &wrong(word, 0).to_uppercase()).unwrap();
    assert_eq!(missed.guesses.len(), 1);
    assert_eq!(missed.guesses[0].word, wrong(word, 0));
    assert_eq!(missed.outcome, DailyWordOutcome::Playing);
    assert!(missed.answer.is_none());

    let solved = guess(&store, &c, word).unwrap();
    assert_eq!(solved.outcome, DailyWordOutcome::Solved);
    assert_eq!(solved.answer.as_deref(), Some(word));
    assert_eq!(solved.guesses[1].marks, [Right; 5]);
    // The day is kept as it ended, and takes no more guesses.
    assert_eq!(day(&store, &c).unwrap().guesses.len(), 2);
    assert_eq!(
        guess(&store, &c, wrong(word, 1)).unwrap_err().code,
        "daily_word_over"
    );
}

#[test]
fn six_wrong_guesses_end_the_day_and_another_dsp_has_a_day_of_its_own() {
    let (_root, store, c) = ready();
    let today = day(&store, &c).unwrap().day;
    let word = answer(&store.key, &c.dsp.id, &today);
    for nth in 0..5 {
        let played = guess(&store, &c, wrong(word, nth)).unwrap();
        assert_eq!(played.outcome, DailyWordOutcome::Playing);
    }
    let last = guess(&store, &c, wrong(word, 5)).unwrap();
    assert_eq!(last.outcome, DailyWordOutcome::Missed);
    assert_eq!(last.answer.as_deref(), Some(word));

    let other = store
        .new_dsp("Other DSP", "UTC", &c.auth.user.id, false)
        .unwrap()
        .id;
    let theirs = store
        .daily_word_guesses(&other, &c.auth.user.id, &today)
        .unwrap();
    assert!(theirs.is_empty());
}
