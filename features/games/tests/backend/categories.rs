use super::*;
use crate::backend::fixture::ready;
use std::collections::HashSet;

#[test]
fn each_board_has_four_disjoint_groups_and_a_unique_set_of_tiles() {
    let mut boards = HashSet::new();
    for (date, groups) in puzzle::LIBRARY.iter() {
        let mut words = Vec::new();
        for group in groups {
            assert!(!group.title.trim().is_empty(), "{date}");
            for word in &group.words {
                assert!(!word.trim().is_empty(), "{date}");
                words.push(word.trim().to_uppercase());
            }
        }
        words.sort();
        words.dedup();
        assert_eq!(words.len(), 16, "{date}");
        assert!(boards.insert(words), "{date}");
    }
}

#[test]
fn shuffled_turns_reveal_only_solved_groups_and_score_once() {
    let (_root, db, mut c) = ready();
    c.acting.id =
        dispatch_core::testing::owner_of(&db, &c.dsp.id, "categories@example.test", "Player")
            .unwrap();
    let start = board(&db, &c, None).unwrap();
    let day = &start.day;
    let p = puzzle(&db, day).unwrap();
    let send = |turn, guess: [u8; 4]| {
        board(
            &db,
            &c,
            Some((
                day,
                turn,
                guess.map(|tile| p.order.iter().position(|&t| t == tile).unwrap()),
            )),
        )
    };
    assert_eq!(start.tiles.iter().collect::<HashSet<_>>().len(), 16);
    assert!(start.groups.is_empty() && start.result.is_none());
    assert!(start.last_guess.is_none());
    let miss = send(0, [0, 1, 2, 4]).unwrap();
    let recovered = board(&db, &c, None).unwrap();
    assert!(recovered.one_away);
    assert_eq!(
        recovered.last_guess.unwrap().map(|i| p.order[i]),
        [0, 1, 2, 4]
    );
    assert!(miss.one_away && miss.groups.is_empty() && miss.result.is_none());
    assert_eq!(send(1, [4, 2, 0, 1]).unwrap_err().code, "already_tried");
    let first = send(1, [14, 15, 12, 13]).unwrap();
    assert_eq!(first.groups.len(), 1);
    assert_eq!(first.groups[0].level, 3);
    assert_eq!(
        first.groups[0].tiles.map(|t| &first.tiles[t]),
        p.groups[3].words.each_ref()
    );
    assert_eq!(send(2, [12, 1, 2, 3]).unwrap_err().code, "invalid_tiles");
    assert_eq!(board(&db, &c, None).unwrap().turn, 2);
    send(2, [0, 1, 2, 3]).unwrap();
    let end = send(3, [4, 5, 6, 7]).unwrap();
    assert_eq!(end.groups.len(), 4);
    let result = end.result.unwrap();
    assert_eq!(result.points, 75);
    assert_eq!(
        result.history,
        [[0, 0, 0, 1], [3; 4], [0; 4], [1; 4], [2; 4]]
    );
    assert_eq!(result.streak, 1);
    assert_eq!(
        send(5, [8, 9, 10, 11]).unwrap_err().code,
        "categories_moved"
    );
    let stats = statistics(&db, &c).unwrap();
    assert_eq!(
        (stats.solved, stats.perfect, stats.hardest_first),
        (1, 0, 1)
    );
    assert_eq!(stats.mine.points, 75);
}

#[test]
fn fourth_mistake_completes_a_zero_point_day() {
    let (_root, db, mut c) = ready();
    c.acting.id =
        dispatch_core::testing::owner_of(&db, &c.dsp.id, "categories@example.test", "Player")
            .unwrap();
    let day = today().unwrap();
    let p = puzzle(&db, &day).unwrap();
    for turn in 0..4 {
        let tiles =
            [0, 1, 4, 8 + turn as u8].map(|tile| p.order.iter().position(|&t| t == tile).unwrap());
        let next = board(&db, &c, Some((&day, turn, tiles))).unwrap();
        assert!(!next.one_away);
        if turn < 3 {
            assert!(next.result.is_none() && next.groups.is_empty());
        } else {
            let result = next.result.unwrap();
            assert_eq!((result.points, result.streak), (0, 1));
            assert_eq!(next.groups.len(), 4);
            assert!(next.groups.iter().all(|g| !g.solved));
        }
    }
}
