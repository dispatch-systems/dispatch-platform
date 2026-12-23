//! Wordy's rules, against a real store in a temporary directory.
use super::*;
use crate::backend::daily::{Period, Turn, day_before, standings};
use crate::backend::fixture::ready;
use crate::backend::introduced::IntroducedStore;
use WordyMark::{Absent, Elsewhere, Right};

/// `word` guessed on the board as the member's page shows it now.
fn try_word(store: &Store, c: &Context, word: &str) -> Result<Wordy> {
    let shown = day(store, c)?;
    guess(store, c, word, &shown.day, shown.guesses.len())
}

/// Another player: `first last`, one of the people of `dsp`.
fn player(
    c: &Context,
    dsp: &dispatch_core::accounts::api::types::Dsp,
    first: &str,
    last: &str,
) -> Context {
    let mut other = c.clone();
    other.dsp = dsp.clone();
    other.acting.id = format!("user_{first}_{last}").to_lowercase();
    other.acting.first_name = first.to_owned();
    other.acting.last_name = last.to_owned();
    other
}

/// The player's `day` with `wrong` words guessed that aren't its word, then the word itself
/// when `solved`.
fn plays(store: &Store, c: &Context, day: &str, wrong_guesses: usize, solved: bool) -> Wordy {
    let word = answer(store, day).unwrap();
    let words = (0..wrong_guesses)
        .map(|nth| wrong(&word, nth))
        .chain(solved.then_some(word.as_str()));
    let mut last = None;
    for (turn, guessed) in words.enumerate() {
        last = Some(play(store, c, day.to_owned(), guessed, day, turn).unwrap());
    }
    last.unwrap()
}

/// The leaderboard's rows as `c` sees them on `day`: each player's rank, name, DSP and points.
fn rows(
    store: &Store,
    c: &Context,
    day: &str,
    period: Period,
    own: bool,
) -> Vec<(i64, String, String, i64)> {
    standings(&SCORES, store, c, day, period, own)
        .unwrap()
        .rows
        .into_iter()
        .map(|row| (row.rank, row.name, row.dsp, row.points))
        .collect()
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
    // Guard both reviewed pools against truncation and accidental reintroduction.
    assert_eq!(ANSWERS.len(), 1_653);
    assert!(WORDS.len() >= 11_194);
    assert!(ANSWERS.windows(2).all(|pair| pair[0] < pair[1]));
    let guesses = include_str!("../../tooling/wordy-guess-only.txt").split_whitespace();
    for word in guesses {
        assert!(WORDS.contains(word), "lost guess: {word}");
        assert!(ANSWERS.binary_search(&word).is_err(), "guess only: {word}");
    }
    for word in include_str!("../../tooling/wordy-blocked.txt").split_whitespace() {
        assert!(ANSWERS.binary_search(&word).is_err(), "blocked: {word}");
    }
    for word in ANSWERS.iter() {
        assert!(WORDS.contains(word), "{word} could never be guessed");
        assert!(
            word.len() == 5 && word.bytes().all(|letter| letter.is_ascii_lowercase()),
            "{word} is not five letters"
        );
    }
}

#[test]
fn every_day_retires_its_word_even_when_unopened_or_the_last_available() {
    let (_root, store, c) = ready();
    let first = clock::date("2000-01-01").unwrap();
    let days: Vec<String> = std::iter::successors(Some(first), |day| day.tomorrow().ok())
        .map(|day| day.to_string())
        .take(ANSWERS.len() + 1)
        .collect();
    // Every word but three has had its day.
    let (had, left) = ANSWERS.split_at(ANSWERS.len() - 3);
    let (past, next) = days.split_at(had.len());
    store
        .platform
        .transaction(|| {
            had.iter()
                .zip(past)
                .try_for_each(|(word, day)| store.keep_wordy_word(day, word))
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

    // A stale concurrent pick can neither reuse an answer nor replace an assignment.
    store.keep_wordy_word(&next[3], &third).unwrap();
    store.keep_wordy_word(&next[2], "furze").unwrap();
    assert_eq!(answer(&store, &next[2]).unwrap(), third);
    assert_eq!(
        answer(&store, &next[3]).unwrap_err().code,
        "wordy_exhausted"
    );
    assert_eq!(store.wordy_word(&next[3]).unwrap(), None);

    // Demo setup must still finish without inventing or recycling a Wordy answer.
    crate::backend::demo::demo(&store, &c.dsp.id, "UTC").unwrap();
    assert_eq!(day(&store, &c).unwrap_err().code, "wordy_exhausted");
}

#[test]
fn a_day_keeps_its_original_answer_and_retired_words_are_still_guesses() {
    let (_root, store, c) = ready();
    let old = "2030-03-01";
    let next = "2030-03-02";
    // An existing assignment from before the curation remains solvable.
    store.keep_wordy_word(old, "furze").unwrap();
    let solve = play(&store, &c, old.to_owned(), "furze", old, 0).unwrap();
    assert_eq!(solve.outcome, WordyOutcome::Solved);
    let guess = play(&store, &c, next.to_owned(), "furze", next, 0).unwrap();
    assert_eq!(guess.outcome, WordyOutcome::Playing);
    assert_eq!(guess.guesses[0].word, "furze");
}

#[test]
fn a_day_ends_when_its_word_is_guessed_and_shows_the_word_only_then() {
    let (_root, store, c) = ready();
    let start = day(&store, &c).unwrap();
    assert_eq!(start.outcome, WordyOutcome::Playing);
    assert!(start.guesses.is_empty() && start.answer.is_none());
    let word = &answer(&store, &start.day).unwrap();

    // What isn't a word is refused, and takes no guess.
    assert_eq!(
        try_word(&store, &c, "zzzzz").unwrap_err().code,
        "not_a_word"
    );
    let missed = try_word(&store, &c, &wrong(word, 0).to_uppercase()).unwrap();
    assert_eq!(missed.guesses.len(), 1);
    assert_eq!(missed.guesses[0].word, wrong(word, 0));
    assert_eq!(missed.outcome, WordyOutcome::Playing);
    assert!(missed.answer.is_none());

    let solved = try_word(&store, &c, word).unwrap();
    assert_eq!(solved.outcome, WordyOutcome::Solved);
    assert_eq!(solved.answer.as_ref(), Some(word));
    assert_eq!(solved.guesses[1].marks, [Right; 5]);
    // The day is kept as it ended, and takes no more guesses.
    assert_eq!(day(&store, &c).unwrap().guesses.len(), 2);
    assert_eq!(
        try_word(&store, &c, wrong(word, 1)).unwrap_err().code,
        "wordy_over"
    );
}

#[test]
fn a_guess_from_a_board_that_is_behind_takes_no_guess() {
    let (_root, store, c) = ready();
    let today = day(&store, &c).unwrap().day;
    let word = &answer(&store, &today).unwrap();
    try_word(&store, &c, wrong(word, 0)).unwrap();
    let kept = || SCORES.guesses(&store, &c.dsp.id, &c.acting.id, &today);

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
    let late = SCORES
        .keep_turn(
            &store,
            &Turn {
                dsp: &c.dsp.id,
                user: &c.acting.id,
                name: "Glenn P.",
                ranked: true,
                day: &today,
                yesterday: &day_before(&today).unwrap(),
                before: &[],
                after: &raced,
                points: None,
            },
        )
        .unwrap();
    assert!(!late);
    assert_eq!(kept().unwrap(), first);
    // Nor does it count as a second day played.
    let standing = SCORES
        .standing(&store, &c.dsp.id, &c.acting.id, &today)
        .unwrap();
    assert_eq!(standing.played, 1);
}

#[test]
fn six_wrong_guesses_end_the_day_and_another_dsp_has_a_day_of_its_own() {
    let (_root, store, c) = ready();
    let today = day(&store, &c).unwrap().day;
    let word = &answer(&store, &today).unwrap();
    for nth in 0..5 {
        let played = try_word(&store, &c, wrong(word, nth)).unwrap();
        assert_eq!(played.outcome, WordyOutcome::Playing);
    }
    let last = try_word(&store, &c, wrong(word, 5)).unwrap();
    assert_eq!(last.outcome, WordyOutcome::Missed);
    assert_eq!(last.answer.as_ref(), Some(word));

    let other = store
        .new_dsp("Other DSP", "UTC", &c.acting.id, false)
        .unwrap()
        .id;
    let theirs = SCORES
        .guesses(&store, &other, &c.acting.id, &today)
        .unwrap();
    assert!(theirs.is_empty());
}

#[test]
fn a_day_scores_by_its_guesses_and_days_completed_in_a_row_make_a_streak() {
    let (_root, store, c) = ready();
    let standing = |day: &str| {
        let mine = standings(&SCORES, &store, &c, day, Period::AllTime, false)
            .unwrap()
            .mine;
        (mine.played, mine.points, mine.streak, mine.best_streak)
    };
    assert_eq!(standing("2030-03-01"), (0, 0, 0, 0));

    // Solved on the first guess, then on the third the day after.
    plays(&store, &c, "2030-03-01", 0, true);
    assert_eq!(standing("2030-03-01"), (1, 6, 1, 1));
    plays(&store, &c, "2030-03-02", 2, true);
    assert_eq!(standing("2030-03-02"), (2, 10, 2, 2));

    // A day begun counts as played from its first guess, and the streak runs while it lasts.
    plays(&store, &c, "2030-03-03", 1, false);
    assert_eq!(standing("2030-03-03"), (3, 10, 2, 2));
    // Left unfinished, it scored nothing and the streak is over.
    assert_eq!(standing("2030-03-04"), (3, 10, 0, 2));

    // Solved on the last guess: one point, and a streak begun again.
    plays(&store, &c, "2030-03-04", 5, true);
    assert_eq!(standing("2030-03-04"), (4, 11, 1, 2));
    // All six guesses count toward the streak even when no points are earned.
    let missed = plays(&store, &c, "2030-03-05", 6, false);
    assert_eq!(missed.outcome, WordyOutcome::Missed);
    let result = missed.result.unwrap();
    assert_eq!((result.points, result.streak, result.rank), (0, 2, Some(1)));
    assert_eq!(standing("2030-03-05"), (5, 11, 2, 2));
    // Only a day nobody finished breaks this run.
    plays(&store, &c, "2030-03-06", 0, true);
    assert_eq!(standing("2030-03-07"), (6, 17, 3, 3));
    assert_eq!(standing("2030-03-08"), (6, 17, 0, 3));
}

#[test]
fn the_leaderboard_ranks_every_dsps_players_with_ties_sharing_a_rank() {
    let (_root, store, glenn) = ready();
    let north = store
        .new_dsp("Other DSP", "UTC", &glenn.acting.id, false)
        .unwrap();
    store.enable_all_features(&north.id).unwrap();
    store.set_code(&north.id, "north").unwrap();
    let north = store.find_dsp(&north.id).unwrap();
    let maria = player(&glenn, &glenn.dsp, "Maria", "Gomez");
    let (devon, lena) = (
        player(&glenn, &north, "Devon", "Reyes"),
        player(&glenn, &north, "Lena", "Kim"),
    );
    // A platform owner looking into the DSP: no account of its people.
    let mut visitor = player(&glenn, &glenn.dsp, "Platform", "Owner");
    visitor.acting.platform_owner = true;

    let (day, next) = ("2030-03-30", "2030-03-31");
    plays(&store, &glenn, day, 1, true);
    plays(&store, &maria, day, 1, true);
    plays(&store, &devon, day, 3, true);
    plays(&store, &lena, day, 1, false);
    plays(&store, &visitor, day, 0, true);

    let row = |rank, name: &str, dsp: &str, points| (rank, name.to_owned(), dsp.to_owned(), points);
    // The same points share a rank, and the next rank counts them both. A day still going
    // is not on today's, and the visitor is on none.
    let today = [
        row(1, "Glenn P.", "summit", 5),
        row(1, "Maria G.", "summit", 5),
        row(3, "Devon R.", "north", 3),
    ];
    assert_eq!(rows(&store, &glenn, day, Period::Today, false), today);
    assert_eq!(rows(&store, &devon, day, Period::Today, false), today);
    assert_eq!(rows(&store, &glenn, day, Period::Today, true), today[..2]);
    assert_eq!(
        rows(&store, &devon, day, Period::Today, true),
        [row(1, "Devon R.", "north", 3)]
    );
    // The month's counts every day of it, begun or over.
    let mut month = today.to_vec();
    month.push(row(4, "Lena K.", "north", 0));
    assert_eq!(rows(&store, &glenn, day, Period::Month, false), month);

    let seen = standings(&SCORES, &store, &devon, day, Period::Today, false).unwrap();
    assert_eq!(
        seen.rows.iter().map(|row| row.you).collect::<Vec<_>>(),
        [false, false, true]
    );
    // The visitor has a standing of their own, and no row.
    let theirs = standings(&SCORES, &store, &visitor, day, Period::Today, false).unwrap();
    assert_eq!((theirs.mine.points, theirs.mine.streak), (6, 1));
    assert!(theirs.rows.iter().all(|row| !row.you));

    // The next day is another's: today's has it alone, and every day's adds them up.
    plays(&store, &devon, next, 0, true);
    assert_eq!(
        rows(&store, &glenn, next, Period::Today, false),
        [row(1, "Devon R.", "north", 6)]
    );
    assert_eq!(
        rows(&store, &glenn, next, Period::AllTime, false),
        [
            row(1, "Devon R.", "north", 9),
            row(2, "Glenn P.", "summit", 5),
            row(2, "Maria G.", "summit", 5),
            row(4, "Lena K.", "north", 0),
        ]
    );
    // Switching Games off keeps the scores but removes the DSP before ranks are assigned.
    let switch = |on| {
        store
            .set_feature(&north.id, "games", on, &glenn.acting.id)
            .unwrap()
    };
    switch(false);
    for period in [Period::Today, Period::Month, Period::AllTime] {
        assert_eq!(rows(&store, &glenn, day, period, false), today[..2]);
    }
    switch(true);
    assert_eq!(
        rows(&store, &glenn, next, Period::AllTime, false)[0],
        row(1, "Devon R.", "north", 9)
    );
    // A new month begins with nobody on it.
    assert_eq!(rows(&store, &glenn, "2030-04-01", Period::Month, false), []);
}

#[test]
fn the_leaderboard_lists_fifty_players_and_the_member_wherever_they_stand() {
    let (_root, store, c) = ready();
    let day = "2030-03-10";
    for nth in 0..51 {
        let other = player(&c, &c.dsp, "Player", &format!("{nth:02}"));
        plays(&store, &other, day, 0, true);
    }
    // Level on points with everyone else, and last by name: only a longer streak lists them.
    let steady = player(&c, &c.dsp, "Steady", "Player");
    plays(&store, &steady, "2030-03-09", 0, true);
    plays(&store, &steady, day, 0, true);
    let result = plays(&store, &c, day, 5, true).result.unwrap();
    let board = standings(&SCORES, &store, &c, day, Period::Today, false).unwrap();
    assert_eq!(board.rows.len(), 51);
    assert!(board.rows[..50].iter().all(|row| row.rank == 1 && !row.you));
    assert_eq!(
        (board.rows[0].name.as_str(), board.rows[0].streak),
        ("Steady P.", 2)
    );
    let mine = &board.rows[50];
    assert_eq!((mine.rank, mine.points, mine.you), (53, 1, true));
    // The day's result places them just where the leaderboard does.
    assert_eq!(result.rank, Some(53));
}

#[test]
fn a_removed_members_days_and_a_deleted_dsps_go_from_the_leaderboard() {
    let (_root, store, glenn) = ready();
    let north = store
        .new_dsp("Other DSP", "UTC", &glenn.acting.id, false)
        .unwrap();
    store.enable_all_features(&north.id).unwrap();
    let (maria, devon) = (
        player(&glenn, &glenn.dsp, "Maria", "Gomez"),
        player(&glenn, &north, "Devon", "Reyes"),
    );
    let day = "2030-03-10";
    for each in [&glenn, &maria, &devon] {
        plays(&store, each, day, 0, true);
    }
    let names = || -> Vec<String> {
        rows(&store, &glenn, day, Period::AllTime, false)
            .into_iter()
            .map(|row| row.1)
            .collect()
    };
    assert_eq!(names(), ["Devon R.", "Glenn P.", "Maria G."]);

    store
        .introduce(&maria.dsp.id, &maria.acting.id, "wordy")
        .unwrap();
    let deleting = &crate::FEATURE.deleting;
    (deleting.forget_member.unwrap())(&store, &maria.dsp.id, &maria.acting.id).unwrap();
    assert_eq!(names(), ["Devon R.", "Glenn P."]);
    assert!(
        store
            .introduced(&maria.dsp.id, &maria.acting.id)
            .unwrap()
            .is_empty()
    );
    assert!(
        SCORES
            .guesses(&store, &maria.dsp.id, &maria.acting.id, day)
            .unwrap()
            .is_empty()
    );
    (deleting.forget.unwrap())(&store, &north.id).unwrap();
    assert_eq!(names(), ["Glenn P."]);
    assert!(
        SCORES
            .guesses(&store, &north.id, &devon.acting.id, day)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn saved_losses_rebuild_the_best_run_and_the_latest_run_separately() {
    let (_root, store, c) = ready();
    for (day, tries, won) in [
        ("2030-03-01", 6, false),
        ("2030-03-02", 0, true),
        ("2030-03-03", 6, false),
        ("2030-03-04", 2, false),
        ("2030-03-05", 6, false),
    ] {
        plays(&store, &c, day, tries, won);
    }
    // Older releases see the one solve, even after the new release saves losses.
    let legacy: Vec<(i64, i64, String)> = store
        .platform
        .query_as(
            "SELECT streak,best_streak,solved_on FROM games_wordy_players WHERE dsp_id=? AND user_id=?",
            [&c.dsp.id, &c.acting.id],
        )
        .unwrap();
    assert_eq!(legacy, [(0, 1, "2030-03-02".to_owned())]);
    let mine = standings(&SCORES, &store, &c, "2030-03-06", Period::Today, true)
        .unwrap()
        .mine;
    assert_eq!(
        (mine.played, mine.points, mine.streak, mine.best_streak),
        (5, 6, 1, 3)
    );
    // A game saved by the old release during rollback uses the same play format.
    plays(&store, &c, "2030-03-06", 6, false);
    for period in [Period::Today, Period::Month, Period::AllTime] {
        let board = standings(&SCORES, &store, &c, "2030-03-06", period, true).unwrap();
        assert_eq!((board.mine.streak, board.mine.best_streak), (2, 3));
        assert_eq!(board.rows[0].streak, 2);
    }
}

#[test]
fn numbering_counts_unopened_days_and_resets_at_pacific_midnight() {
    let (_root, store, c) = ready();
    let open = |day: &str| on(&store, &c, day.to_owned()).unwrap();
    let first = open("2030-03-09");
    assert!(first.result.is_none());
    let hour = 3_600_000;
    assert_eq!(open("2030-03-10").resets_at - first.resets_at, 23 * hour);
    assert_eq!(open("2030-03-13").number, first.number + 4);
    let fall = open("2030-11-01");
    assert_eq!(open("2030-11-03").resets_at - fall.resets_at, 49 * hour);
}
