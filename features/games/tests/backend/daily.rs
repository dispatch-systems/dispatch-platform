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
    let guesses = vec!["123456".to_owned(); 5];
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
                    after: if dsp == &home {
                        &guesses
                    } else {
                        &guesses[..1]
                    },
                    points: (dsp == &home).then_some(200),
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
    let codes = HashMap::from([
        (home.clone(), "home".to_owned()),
        (away.clone(), "away".to_owned()),
    ]);
    let all = Ranking {
        days: None,
        over: false,
        within: &codes,
        yesterday,
        listed: LISTED,
        dsp: &home,
        user: &kept,
    };
    let forgotten = |dsp| {
        Game::Huey
            .guesses(&db, dsp, &removed, day)
            .unwrap()
            .is_empty()
    };
    let remaining = Game::Huey.ranked(&db, &all).unwrap();
    assert_eq!(remaining.len(), 3);
    assert!(remaining.iter().any(|row| row.user == "demo_0"));
    assert_eq!(
        Game::Huey.guesses(&db, &home, &owner, day).unwrap(),
        guesses
    );
    assert!(forgotten(&home));
    assert!(!forgotten(&away));

    // The other DSP has no finished palettes today. Its directory is needed for
    // all time, but losing access to it must not break today or erase its scores.
    db.forget_dsp(&away);
    let folder = db.dsp_folder(&away).unwrap();
    let offline = folder.with_extension("offline");
    std::fs::rename(&folder, &offline).unwrap();
    let today = Ranking {
        days: Some((day, day)),
        over: true,
        ..all
    };
    let finished = Game::Huey.ranked(&db, &today).unwrap();
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].user, kept);
    assert!(Game::Huey.ranked(&db, &all).is_err());
    assert!(!forgotten(&away));
    std::fs::rename(&offline, &folder).unwrap();

    testing::set_dsp_status(&db, &away, "suspended").unwrap();
    db.delete_dsp(&away, "Other DSP", &owner).unwrap();
    assert!(forgotten(&away));
    let remaining = Game::Huey.ranked(&db, &all).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].user, kept);
}
