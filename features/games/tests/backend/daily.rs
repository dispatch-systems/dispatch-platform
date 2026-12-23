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

#[test]
fn a_day_shows_how_far_it_has_gone_however_its_game_keeps_it() {
    let (_root, db, c) = crate::backend::fixture::ready();
    let day = today().unwrap();
    let shown = |game| progress(game, &db, &c, &day).unwrap();
    // Nothing is played by looking, and no other day counts.
    let games = [Game::Huey, Game::Vault, Game::Categories];
    assert_eq!(games.map(shown), [0; 3]);
    let keep = |game: Game, day: &str, before: &[String], after: &[String], points| {
        let turn = Turn {
            dsp: &c.dsp.id,
            user: &c.acting.id,
            name: "Glenn P.",
            ranked: true,
            day,
            yesterday: "",
            before,
            after,
            points,
        };
        assert!(game.keep_turn(&db, &turn).unwrap());
    };
    let colors = ["123456", "654321"].map(str::to_owned);
    keep(Game::Huey, &day_before(&day).unwrap(), &[], &colors, None);
    assert_eq!(shown(Game::Huey), 0);
    // Two of five rounds.
    keep(Game::Huey, &day, &[], &colors, None);
    assert_eq!(shown(Game::Huey), 40);

    // A hint alone begins Vault's day; then one of its six guesses.
    let hint = vault::Action::Hint;
    let board = vault::board(&db, &c, Some((&day, 0, hint))).unwrap();
    assert!(board.guesses.is_empty());
    assert_eq!(shown(Game::Vault), 1);
    let hinted = Game::Vault
        .guesses(&db, &c.dsp.id, &c.acting.id, &day)
        .unwrap();
    let guessed = hinted[0].replace("\"guesses\":[]", "\"guesses\":[[1,2,3,4]]");
    keep(Game::Vault, &day, &hinted, &[guessed], None);
    assert_eq!(shown(Game::Vault), 16);

    // Categories goes by whichever is nearer its end: groups found, or mistakes.
    let play = |guesses: &str, solved: &str| {
        [format!("{{\"guesses\":[{guesses}],\"solved\":[{solved}]}}")]
    };
    let missed = play("[0,1,2,4]", "");
    keep(Game::Categories, &day, &[], &missed, None);
    assert_eq!(shown(Game::Categories), 25);
    let found = play("[0,1,2,4],[0,1,2,3],[4,5,6,7]", "0,1");
    keep(Game::Categories, &day, &missed, &found, None);
    assert_eq!(shown(Game::Categories), 50);
    // Over is over, though a few of the turns there were are all it took.
    keep(
        Game::Categories,
        &day,
        &found,
        &play("[0,1,2,3]", "0"),
        Some(100),
    );
    assert_eq!(shown(Game::Categories), 100);
}
