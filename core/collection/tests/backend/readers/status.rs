//! When reads that keep failing make their reader failing: half an hour on at any interval, then
//! for as long as they fail, and neither for one alone nor for what failed before a rest.
use super::*;

const MINUTE: i64 = 60 * 1000;

#[test]
fn reads_that_keep_failing_are_failing_from_half_an_hour_on_at_any_interval() {
    let looks = 0..600;
    for (minutes, first) in [(1, 31), (5, 35), (10, 35), (15, 35), (30, 35), (60, 65)] {
        let every = minutes * MINUTE;
        // Each begins a moment after its slot, and is recorded as it ends: five minutes on, or
        // just before the next.
        let took = (every - 10_000).min(5 * MINUTE);
        let read = |slot: i64| {
            (
                slot * every + [7, 0, 3][slot as usize % 3],
                slot * every + took,
            )
        };
        let told = |now: i64| {
            let reads = (0..looks.end / minutes).rev().map(read);
            let failed: Vec<i64> = reads
                .filter(|(_, ended)| *ended <= now)
                .map(|(began, _)| began)
                .collect();
            failing(&failed, every, now)
        };
        let changes: Vec<i64> = (looks.clone().skip(1))
            .filter(|look| told(look * MINUTE) != told((look - 1) * MINUTE))
            .collect();
        assert_eq!(changes, [first], "every {minutes} minutes");
    }
}

#[test]
fn what_failed_before_a_rest_says_nothing_of_now() {
    let now = 600 * MINUTE;
    let failed = |ago: &[i64]| {
        let began: Vec<i64> = ago.iter().map(|ago| now - ago * MINUTE).collect();
        failing(&began, 5 * MINUTE, now)
    };
    // Its connection waited 40 minutes for a person: it hasn't read since, then fails once.
    assert!(!failed(&[40, 45, 50, 75]));
    assert!(!failed(&[1, 40, 45, 50, 75]));
    assert!(failed(&[1, 6, 11, 16, 21, 26, 31, 75]));
}
