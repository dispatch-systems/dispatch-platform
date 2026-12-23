use super::*;
use crate::backend::{
    daily::{Period, standings},
    fixture::ready,
    wordy,
};

#[test]
fn every_combination_has_truthful_facts_even_with_zero_first() {
    assert_eq!(CODES.len(), 5040);
    for code in CODES.iter() {
        let guesses = [[0, 1, 2, 3], [9, 8, 7, 6]];
        for fact in hints::facts(code, &guesses) {
            assert!(fact.matches(code), "{code:?} {}", fact.text());
        }
    }
    assert_eq!(feedback(&[6, 4, 1, 8], &[4, 5, 6, 8]), (1, 2));
    assert_eq!(feedback(&[0, 4, 1, 8], &[2, 3, 6, 9]), (0, 0));
}

#[test]
fn hints_narrow_the_possibilities_and_stop_when_the_code_is_known() {
    let answer = [6, 4, 1, 8];
    let guesses = [[2, 0, 3, 4], [0, 1, 7, 2], [6, 8, 3, 9], [4, 5, 6, 8]];
    let mut possible = vec![
        answer,
        [4, 8, 1, 6],
        [5, 8, 6, 0],
        [6, 2, 5, 8],
        [6, 5, 8, 0],
        [6, 7, 4, 8],
    ];
    let mut used = Vec::new();
    for _ in 0..3 {
        let next = hints::choose(&answer, &guesses, &used).unwrap();
        if possible.len() == 1 {
            assert!(next.is_none());
            break;
        }
        let hint = next.unwrap();
        let count = possible.len();
        possible.retain(|c| hint.matches(c));
        assert!(possible.contains(&answer) && possible.len() < count);
        used.push(hint);
    }
    let mut unique = guesses;
    unique[3] = [6, 1, 4, 8];
    assert!(hints::choose(&answer, &unique, &[]).unwrap().is_none());
}

#[test]
fn one_sixth_attempt_scores_once_and_does_not_touch_wordy() {
    let (_root, db, mut c) = ready();
    c.acting.id =
        dispatch_core::testing::owner_of(&db, &c.dsp.id, "player@example.test", "Glenn").unwrap();
    let day = today().unwrap();
    db.platform
        .exec(
            "INSERT INTO games_vault_days (day,code) VALUES (?, '0123') ON CONFLICT(day) DO UPDATE SET code=excluded.code",
            [&day],
        )
        .unwrap();
    let send = |turn, action| board(&db, &c, Some((&day, turn, action)));
    for turn in 0..3 {
        let shown = send(turn, Action::Hint).unwrap();
        assert_eq!(shown.hints.len(), turn + 1);
        assert_eq!(shown.answer, None);
        assert_eq!(
            send(turn, Action::Guess("0123")).unwrap_err().code,
            "vault_moved"
        );
    }
    assert_eq!(send(3, Action::Hint).unwrap_err().code, "no_hints");
    for (i, code) in ["1234", "5678", "8901", "2345", "9876"].iter().enumerate() {
        assert_eq!(send(i + 3, Action::Guess(code)).unwrap().points, None);
    }
    let solved = send(8, Action::Guess("0123")).unwrap();
    assert_eq!(solved.answer.as_deref(), Some("0123"));
    assert_eq!((solved.points, solved.rank), (Some(1), Some(1)));
    assert_eq!(
        send(9, Action::Guess("0123")).unwrap_err().code,
        "vault_moved"
    );
    let stats = statistics(&db, &c).unwrap();
    assert_eq!(
        (stats.opened, stats.best, stats.hints, stats.without_hints),
        (1, Some(6), 3, 0)
    );
    assert_eq!(
        (stats.mine.points, stats.mine.streak, stats.mine.played),
        (1, 1, 1)
    );
    assert_eq!(
        wordy::SCORES
            .standing(&db, &c.dsp.id, &c.acting.id, &day)
            .unwrap()
            .played,
        0
    );
    assert!(
        standings(&SCORES, &db, &c, &day, Period::Today, true)
            .unwrap()
            .rows
            .iter()
            .any(|row| row.you && row.points == 1)
    );
    let mut other = c.clone();
    other.acting.id =
        dispatch_core::testing::owner_of(&db, &c.dsp.id, "second@example.test", "Alex").unwrap();
    for (turn, code) in ["1234", "5678", "8901", "2345", "9876", "4567"]
        .iter()
        .enumerate()
    {
        let day = board(&db, &other, Some((&day, turn, Action::Guess(code)))).unwrap();
        assert_eq!(day.answer.as_deref(), (turn == 5).then_some("0123"));
        assert_eq!(day.points, (turn == 5).then_some(0));
    }
    assert_eq!(
        board(&db, &other, Some((&day, 6, Action::Guess("0123"))))
            .unwrap_err()
            .code,
        "vault_moved"
    );
    let lost = board(&db, &other, None).unwrap();
    assert_eq!((lost.streak, lost.rank), (1, Some(2)));
    (crate::FEATURE.deleting.forget_member.unwrap())(&db, &c.dsp.id, &c.acting.id).unwrap();
    assert_eq!(statistics(&db, &c).unwrap().mine.played, 0);
    assert!(board(&db, &c, None).unwrap().guesses.is_empty());
    assert_eq!(statistics(&db, &other).unwrap().mine.played, 1);
    // An unfinished board left by an older release after its player lost membership.
    let mut removed = c.clone();
    removed.acting.id = "removed".to_owned();
    board(&db, &removed, Some((&day, 0, Action::Guess("1234")))).unwrap();
    assert_eq!(statistics(&db, &removed).unwrap().mine.played, 1);
    let ranks = standings(&SCORES, &db, &c, &day, Period::AllTime, false).unwrap();
    assert_eq!(ranks.rows.len(), 1);
    assert!(board(&db, &removed, None).unwrap().guesses.is_empty());
    assert_eq!(board(&db, &other, None).unwrap().guesses.len(), 6);
}

#[test]
fn completed_days_extend_a_streak_and_an_unfinished_day_at_midnight_breaks_it() {
    let (_root, db, mut c) = ready();
    c.acting.id =
        dispatch_core::testing::owner_of(&db, &c.dsp.id, "daily@example.test", "Alex").unwrap();
    let play = |day: &str, count: usize, solve: bool| {
        let answer = puzzle(&db, day.to_owned()).unwrap().answer;
        let mut codes = CODES.iter().filter(|code| **code != answer);
        let mut shown = on(&db, &c, day.to_owned(), None).unwrap();
        for turn in 0..count {
            let code = if solve && turn + 1 == count {
                answer
            } else {
                *codes.next().unwrap()
            };
            shown = on(
                &db,
                &c,
                day.to_owned(),
                Some((day, turn, Action::Guess(&digits(&code)))),
            )
            .unwrap();
        }
        shown
    };
    let win = play("2030-03-09", 2, true);
    let loss = play("2030-03-10", 6, false);
    assert_eq!((win.streak, loss.points, loss.streak), (1, Some(0), 2));
    assert_eq!(loss.resets_at - win.resets_at, 23 * 3_600_000);
    let next = play("2030-03-11", 6, false);
    assert_eq!(next.streak, 3);
    let partial = play("2030-03-12", 5, false);
    assert_eq!(
        (partial.streak, partial.points, partial.rank),
        (3, None, None)
    );
    assert_eq!(play("2030-03-13", 0, false).streak, 0);
    let ranks = standings(&SCORES, &db, &c, "2030-03-13", Period::AllTime, true).unwrap();
    assert_eq!(
        (
            ranks.mine.streak,
            ranks.mine.best_streak,
            ranks.rows[0].streak
        ),
        (0, 3, 0)
    );
    assert_eq!(play("2030-03-13", 1, true).streak, 1);
    assert_eq!(play("2030-03-15", 1, true).streak, 1);
}
