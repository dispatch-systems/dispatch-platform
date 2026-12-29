use super::*;

#[test]
fn publication_waits_up_to_ten_minutes_for_collections_running_on_production() {
    // Collections that finish within the wait hold publication until they do.
    let f = Fixture::new();
    let prepared = f.draft();
    let release = f.release();
    f.system.production.borrow_mut()["running"] = json!(2);
    let finish = f.system.elapsed.get() + Duration::from_secs(4 * 60);
    f.system.collections_end.set(Some(finish));
    release.publish(&prepared).unwrap();
    assert!(f.system.has_call(&["-F", "draft=false"]));
    // It goes ahead within one check of their finishing.
    let poll = Duration::from_secs(30);
    assert!((finish..finish + poll).contains(&f.system.elapsed.get()));
    // Ones still running after it refuse publication.
    let f = Fixture::new();
    f.draft();
    let release = f.release();
    f.system.production.borrow_mut()["running"] = json!(1);
    let started = f.system.elapsed.get();
    let refused = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("Collections are running on Production (1)"),
        "{refused}"
    );
    let wait = Duration::from_secs(10 * 60);
    assert!((wait..wait + poll).contains(&(f.system.elapsed.get() - started)));
    assert!(!f.system.has_call(&["-F", "draft=false"]));
}

#[test]
fn production_problems_hold_publication_until_fixed_and_rerun() {
    let f = Fixture::new();
    f.draft();
    let release = f.release();
    let ready = f.system.production.replace(json!({
        "failure":{"since":"2026-11-03T22:00:00Z","attempts":4,
            "error":"Production's updater needs /usr/local/bin/gh"},
        "gh":false,"service":"failed","timer":"inactive",
        "health":"HTTP Error 503: Service Unavailable","free":1u64 << 30,"running":2}));
    let refused = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    for problem in [
        "failed since 2026-11-03T22:00:00Z (4 attempts): Production's updater needs /usr/local/bin/gh",
        "no executable /usr/local/bin/gh",
        "dispatch-production.service is failed",
        "dispatch-production-update.timer is inactive",
        "answered HTTP Error 503: Service Unavailable",
        "has 1.0 GB free",
        "Collections are running on Production (2)",
    ] {
        assert!(refused.contains(problem), "{problem}: {refused}");
    }
    assert!(!f.system.has_call(&["-F", "draft=false"]));
    // Fixed, the same command picks up at publication.
    f.system.production.replace(ready);
    f.system.calls.borrow_mut().clear();
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert!(f.system.has_call(&["-F", "draft=false"]));
    assert!(!f.system.has_call(&["--smoke-only"]));
    assert!(!f.system.has_call(&["gh", "release", "create"]));
}

#[test]
fn production_is_told_to_install_the_release_and_installs_it_by_itself_when_that_fails() {
    for failure in [None, Some("tell")] {
        let f = Fixture::new();
        f.draft();
        let release = f.release();
        if let Some(point) = failure {
            f.system.fail(point);
        }
        assert_eq!(
            release.execute(Stage::Publish, None).unwrap()["stage"],
            "complete"
        );
        // Told once, by its version, in a unit a dropped connection leaves running.
        let calls = f.system.calls.borrow();
        let told: Vec<_> = calls
            .iter()
            .filter_map(|call| call.last().filter(|script| script.contains("systemd-run")))
            .collect();
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("host production --root \"$public\" --release 1.0.0"));
    }
}

#[test]
fn production_is_watched_for_ten_minutes_and_warnings_of_a_new_kind_come_first() {
    let f = Fixture::new();
    let at = |second: i64| {
        jiff::Timestamp::from_millisecond((NOW + second) * 1000 + 5)
            .unwrap()
            .to_string()
    };
    let request = |second: i64, route: &str, status: u64| {
        json!({"at":at(second),"level":"warn","event":"http.request",
            "fields":{"route":route,"status":status,"requestId":second}})
    };
    // Logged by the release before, by the service that runs this one from its first second on,
    // and what isn't a warning.
    let known = request(300, "/api/session", 401);
    let new = request(301, "/api/dsp/routes", 500);
    let migration = json!({"at":at(0),"level":"error","event":"storage.migration_failed",
        "fields":{"kind":"dsp","id":7,"name":"routes","owner":"routes"}});
    f.system.log.replace(vec![
        request(-3600, "/api/session", 401),
        request(-3600, "/api/dsp/jobs", 409),
        migration.clone(),
        json!({"at":at(1),"level":"info","event":"core.started","fields":{}}),
        known.clone(),
        new.clone(),
    ]);
    // Its tunnel drops a request now and then, and ssh can fail for longer.
    let second = Duration::from_secs;
    f.system.untold.set(|at| (at < 90).then_some(20));
    f.system
        .outage
        .set(|at| (200..225).contains(&at).then_some(20));
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    let result = release.execute(Stage::Publish, None).unwrap();
    assert!(f.system.elapsed.get() >= second(600));
    // Already published, the release completes and reports them.
    assert_eq!(result["stage"], "complete");
    assert!(release.journal().unwrap().complete);
    let log = &result["productionLog"];
    assert_eq!(
        (&log["errors"], &log["warnings"], &log["new"]),
        (&json!(1), &json!(2), &json!(2))
    );
    assert_eq!(log["events"], json!([migration, new, known]));
    assert_eq!(
        log["migrationFailures"],
        json!(["dsp routes migration 7 routes"])
    );
    // Run again, it isn't watched again: it has run for ten minutes.
    let watched = f.system.elapsed.get();
    release.execute(Stage::Publish, None).unwrap();
    assert_eq!(f.system.elapsed.get(), watched);
    // A log it can't read doesn't fail the release either.
    let f = Fixture::new();
    f.system.fail("log");
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    let result = release.execute(Stage::Publish, None).unwrap();
    assert_eq!(result["stage"], "complete");
    assert!(result["productionLog"]["problem"].is_string());
}

#[test]
fn a_release_that_does_not_stay_up_ends_in_an_error_naming_the_way_back_and_changes_nothing() {
    let (out, again, unseen) = (
        "went a minute without answering",
        "its service started again",
        "it wasn't seen to have stayed up",
    );
    // What goes wrong, with what the error says and by which second it does.
    for (case, message, told) in [
        ("outage", out, 400),
        // Over before the next time it's asked, with each time it was asked timing out.
        ("a minute's outage", out, 400),
        ("outage as ssh fails too", out, 100),
        // Its last answer before that comes just short of ten minutes, and ssh's just after.
        ("outage at the end", out, 700),
        ("restart", again, 140),
        ("restart as ssh fails", again, 140),
        // Whatever else fails then: reading its log, or saving the Slack app it makes.
        ("restart and no log", again, 140),
        ("outage and no Slack app", out, 400),
        ("ssh failing", unseen, 700),
        ("ssh failing at the end", unseen, 700),
        // Never well both ways at once, though neither fails for a minute.
        ("taking turns at the end", unseen, 700),
    ] {
        let f = Fixture::new();
        let release = f.release();
        io::private_directory(&release.directory).unwrap();
        fs::write(&release.notes, "Notes").unwrap();
        // Where the Slack app is saved, in the way when it's a folder.
        let slack = release.directory.join("v1.0.0-slack-manifest.json");
        let Fake {
            outage,
            untold,
            restarted,
            telling,
            ..
        } = &f.system;
        match case {
            "outage" => outage.set(|at| (300..900).contains(&at).then_some(20)),
            "a minute's outage" => outage.set(|at| (300..355).contains(&at).then_some(20)),
            "outage as ssh fails too" => {
                untold.set(|at| (at < 60).then_some(20));
                outage.set(|at| (5..65).contains(&at).then_some(20));
            }
            "outage at the end" => {
                telling.set(12);
                outage.set(|at| (595..2000).contains(&at).then_some(20));
            }
            "restart" => restarted.set(Some(Duration::from_secs(120))),
            "restart as ssh fails" => {
                untold.set(|at| (at < 90).then_some(20));
                restarted.set(Some(Duration::from_secs(45)));
            }
            "restart and no log" => {
                restarted.set(Some(Duration::from_secs(120)));
                f.system.fail("log");
            }
            "outage and no Slack app" => {
                outage.set(|at| (300..900).contains(&at).then_some(20));
                f.system.slack.borrow_mut().1 = json!({"changed":true});
                fs::create_dir(&slack).unwrap();
            }
            "ssh failing" => untold.set(|_| Some(20)),
            "ssh failing at the end" => untold.set(|at| (at >= 400).then_some(20)),
            _ => {
                outage.set(|at| (at >= 600 && at / 10 % 2 == 1).then_some(0));
                untold.set(|at| (at >= 600 && at / 10 % 2 == 0).then_some(0));
            }
        }
        let error = release
            .execute(Stage::Publish, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(message), "{case}: {error}");
        assert!(
            error.contains("owner's approval") && error.contains("--rollback"),
            "{case}: {error}"
        );
        assert!(!release.journal().unwrap().complete);
        assert_eq!(f.system.listed.borrow()[0]["draft"], false);
        // Going back is the owner's to decide: Production is only read.
        assert!(
            !f.system
                .calls
                .borrow()
                .iter()
                .any(|c| c[0] == "ssh" && c.last().unwrap().contains("--rollback"))
        );
        // Told as soon as it's plain, and run again once it's well, the release completes.
        assert!(f.system.elapsed.get() < Duration::from_secs(told), "{case}");
        outage.set(|_| None);
        untold.set(|_| None);
        if slack.exists() {
            fs::remove_dir(&slack).unwrap();
        }
        let result = release.execute(Stage::Publish, None).unwrap();
        assert_eq!(result["stage"], "complete");
        assert_eq!(f.system.count(&["gh", "release", "create"]), 1);
    }
}

#[test]
fn a_slack_app_the_release_changes_is_saved_to_paste_into_slack() {
    let saved = |release: &Release| release.directory.join("v1.0.0-slack-manifest.json");
    // Unchanged, the release says nothing of Slack.
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    let result = release.execute(Stage::Publish, None).unwrap();
    assert!(result.get("slackManifest").is_none(), "{result}");
    assert!(!saved(&release).exists());
    // Changed, the one Production makes after the install is saved beside the notes, even
    // when a rerun is what sees Production install it.
    let f = Fixture::new();
    let changed = json!({"display_information":{"name":"Dispatch"},
        "oauth_config":{"scopes":{"bot":["chat:write","im:write"]}}});
    f.system.slack.borrow_mut().1 = changed.clone();
    f.system.unhealthy.set(true);
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    assert!(release.execute(Stage::Publish, None).is_err());
    f.system.unhealthy.set(false);
    let result = release.execute(Stage::Publish, None).unwrap();
    assert_eq!(result["slackManifest"], json!(saved(&release)));
    assert_eq!(io::read_json(&saved(&release)).unwrap(), changed);
}
