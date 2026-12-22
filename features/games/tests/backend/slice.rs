use super::*;
use crate::backend::fixture::ready;
use dispatch_core::{foundation::crypto::hmac, testing};

/// Worked out by hand. `tests/frontend/slice.test.ts` holds the page's own sums to the same.
#[test]
fn a_cut_scores_by_how_near_its_smaller_piece_is_to_the_goal() {
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../support/slice-cuts.json")).unwrap();
    for case in cases["cuts"].as_array().unwrap() {
        let shape = &cases["shapes"][case["shape"].as_str().unwrap()];
        let shape: Vec<Point> = serde_json::from_value(shape.clone()).unwrap();
        let line = serde_json::from_value(case["line"].clone()).unwrap();
        let points = cut::points(&shape, line, case["goal"].as_f64().unwrap());
        assert_eq!(
            points.map(u64::from),
            case["points"].as_u64(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn every_shape_fills_its_square_without_crossing_itself() {
    let turns = |[a, b]: Line, c: Point| {
        let [a, b, c] = [a, b, c].map(|p| p.map(i64::from));
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).signum()
    };
    for day in 0..200 {
        let blocks: Vec<_> = (0..8)
            .map(|i| hmac(b"a key", &format!("{day} {i}")))
            .collect();
        let seed: shapes::Seed = blocks.concat().try_into().unwrap();
        for (turn, shape) in shapes::shapes(&seed).iter().enumerate() {
            let of = format!("day {day}, turn {turn}");
            let wide = [0, 1].map(|k| {
                let all = shape.iter().map(|p| p[k]);
                let (low, high) = (all.clone().min().unwrap(), all.max().unwrap());
                assert!(low >= 350 && high <= 3650, "{of}: {low} to {high}");
                high - low
            });
            assert!(wide.iter().max() >= Some(&3299), "{of}: {wide:?} across");
            let edges: Vec<Line> = (0..shape.len())
                .map(|i| [shape[i], shape[(i + 1) % shape.len()]])
                .collect();
            for (i, &one) in edges.iter().enumerate() {
                for &other in &edges[i + 1..] {
                    let crossed = turns(one, other[0]) * turns(one, other[1]) < 0
                        && turns(other, one[0]) * turns(other, one[1]) < 0;
                    assert!(!crossed, "{of}: {one:?} crosses {other:?}");
                }
            }
        }
    }
}

#[test]
fn a_day_shows_one_shape_at_a_time_and_adds_up_its_five_cuts() {
    let (_root, db, mut c) = ready();
    c.acting.id = testing::owner_of(&db, &c.dsp.id, "slice@example.test", "Player").unwrap();
    let start = board(&db, &c, None).unwrap();
    let day = start.day.clone();
    assert!(start.rounds.is_empty() && start.result.is_none());
    let (mut shape, mut seen) = (start.shape.clone(), Vec::new());
    for turn in 0..ROUNDS {
        let current = shape.unwrap();
        // The goal itself on every round but the last, which is 5% out.
        let out = if turn == 4 { 5.0 } else { 0.0 };
        let line = aim(&current, 0.1, GOALS[turn] - out);
        let beside = [[-2000, -2000], [-1900, -2000]];
        let missed = board(&db, &c, Some((&day, turn, beside)));
        assert_eq!(missed.unwrap_err().code, "missed_shape");
        let next = board(&db, &c, Some((&day, turn, line))).unwrap();
        assert_eq!(next.rounds.len(), turn + 1);
        assert_eq!(next.rounds[turn].shape, current);
        assert_eq!(next.rounds[turn].line, line);
        assert_eq!(next.result.is_some(), turn == 4);
        assert!(!seen.contains(&current));
        seen.push(current);
        // The same cut sent again is refused, and takes nothing.
        let again = board(&db, &c, Some((&day, turn, line)));
        assert_eq!(again.unwrap_err().code, "slice_moved");
        assert_eq!(board(&db, &c, None).unwrap().rounds, next.rounds);
        shape = next.shape;
    }
    assert!(shape.is_none());
    let end = board(&db, &c, None).unwrap();
    let points: Vec<_> = end.rounds.iter().map(|round| round.points).collect();
    assert_eq!(points, [100, 100, 100, 100, 60]);
    assert_eq!(end.result.unwrap().streak, 1);
    let standing = SCORES.standing(&db, &c.dsp.id, &c.acting.id, &day).unwrap();
    assert_eq!((standing.points, standing.played), (460, 1));
}
