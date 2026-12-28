use super::*;

#[test]
fn publication_waits_up_to_ten_minutes_for_collections_running_on_production() {
    // Collections that finish within the wait hold publication until they do.
    let f = Fixture::new();
    f.draft();
    let release = f.release();
    f.system.production.borrow_mut()["running"] = json!(2);
    let finish = f.system.elapsed.get() + Duration::from_secs(4 * 60);
    f.system.collections_end.set(Some(finish));
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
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
fn production_log_warnings_errors_and_failed_migrations_are_reported_after_the_install() {
    let f = Fixture::new();
    f.system.log.replace(vec![
        json!({"at":"2026-09-21T00:00:40Z","level":"warn","event":"slack.refused",
            "fields":{"method":"chat.postMessage"}}),
        json!({"at":"2026-09-21T00:00:41Z","level":"error","event":"storage.migration_failed",
            "fields":{"kind":"dsp","id":7,"name":"routes","owner":"routes"}}),
    ]);
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    let result = release.execute(Stage::Publish, None).unwrap();
    // Already published, the release completes and reports them.
    assert_eq!(result["stage"], "complete");
    assert!(release.journal().unwrap().complete);
    let log = &result["productionLog"];
    assert_eq!((&log["errors"], &log["warnings"]), (&json!(1), &json!(1)));
    assert_eq!(
        log["migrationFailures"],
        json!(["dsp routes migration 7 routes"])
    );
    assert_eq!(log["events"], json!(*f.system.log.borrow()));
    // Read from its publication, which Production installs after, so from the new runtime's
    // first start.
    assert!(f.system.calls.borrow().iter().any(|c| {
        c[0] == "ssh"
            && c.last()
                .unwrap()
                .contains("journalctl --user -u dispatch-production.service --since @1789948800 ")
    }));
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
