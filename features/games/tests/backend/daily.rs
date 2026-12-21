//! A release predating Huey can still remove a member or a DSP during rollback.
use super::*;
use dispatch_core::testing;

#[test]
fn huey_forgets_players_removed_while_running_the_wordy_only_release() {
    testing::install(&[], &[&crate::FEATURE]);
    let (_root, db, home) = testing::bootstrapped();
    let owner = testing::platform_owner(&db);
    let away = db.new_dsp("Other DSP", "UTC", &owner, false).unwrap().id;
    let kept = testing::owner_of(&db, &home, "kept@example.test", "Kept").unwrap();
    // Only the other DSP still has a membership under the removed player's ID.
    let removed = testing::owner_of(&db, &away, "other@example.test", "Other").unwrap();
    let day = "2030-03-10";
    let yesterday = "2030-03-09";
    for (dsp, user) in [
        (&home, kept.as_str()),
        (&home, removed.as_str()),
        (&away, removed.as_str()),
        (&away, "demo_0"),
        (&home, owner.as_str()),
    ] {
        Game::Huey
            .keep_turn(
                &db,
                &Turn {
                    dsp,
                    user,
                    name: user,
                    ranked: user != owner,
                    day,
                    yesterday,
                    before: &[],
                    after: &["123456".to_owned()],
                    points: None,
                },
            )
            .unwrap();
    }
    // The old member hook knows only Wordy, but core records the removal.
    db.audit_ref(
        None,
        Some(&home),
        "member.removed",
        "",
        None,
        &[],
        Some(("member", &removed)),
    )
    .unwrap();
    // Nobody opens the leaderboard before the removal ages out of the log.
    db.forget_audit(&home, &[]).unwrap();
    assert!(db.removed_members(&home).unwrap().is_empty());
    let board = || {
        Game::Huey
            .ranked(
                &db,
                &Ranking {
                    days: None,
                    over: false,
                    within: None,
                    yesterday,
                    dsp: &home,
                    user: &kept,
                },
            )
            .unwrap()
    };
    let forgotten = |dsp| {
        Game::Huey
            .guesses(&db, dsp, &removed, day)
            .unwrap()
            .is_empty()
    };
    let remaining = board();
    assert_eq!(remaining.len(), 3);
    assert!(remaining.iter().any(|row| row.user == "demo_0"));
    assert_eq!(
        Game::Huey.guesses(&db, &home, &owner, day).unwrap(),
        ["123456"]
    );
    assert!(forgotten(&home));
    assert!(!forgotten(&away));

    testing::set_dsp_status(&db, &away, "suspended").unwrap();
    db.delete_dsp(&away, "Other DSP", &owner).unwrap();
    assert!(forgotten(&away));
    let remaining = board();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].user, kept);
}
