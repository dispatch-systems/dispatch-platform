use super::*;

#[test]
fn the_release_pins_mains_head_and_only_an_unprepared_pin_moves() {
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    assert_eq!(release.pin(None).unwrap(), f.system.commit);
    // Main moves on; a resumed release keeps its commit until --commit names another.
    let later = merge_to_main(&f.root, "later");
    assert_eq!(release.pin(None).unwrap(), f.system.commit);
    assert_eq!(release.pin(Some("origin/main")).unwrap(), later);
    assert_eq!(
        release.journal().unwrap().commit.as_deref(),
        Some(later.as_str())
    );
    git(&f.root, &["checkout", "-q", "-b", "side", "main"]);
    fs::write(f.root.join("side"), "unmerged").unwrap();
    git(&f.root, &["add", "."]);
    git(&f.root, &["commit", "-m", "side"]);
    let error = release.pin(Some("side")).unwrap_err().to_string();
    assert!(error.contains("must be on main"), "{error}");
    assert_eq!(
        release.journal().unwrap().commit.as_deref(),
        Some(later.as_str())
    );
    assert_eq!(
        release.pin(Some(&f.system.commit)).unwrap(),
        f.system.commit
    );
    f.prepare();
    assert!(release.pin(Some(&later)).is_err());
    assert_eq!(release.pin(None).unwrap(), f.system.commit);
}

#[test]
fn a_release_needs_something_new_on_main_since_the_previous_one() {
    let f = Fixture::new();
    git(
        &f.root,
        &["tag", "v0.9.0", &format!("{}^1", f.system.commit)],
    );
    f.system.listed.replace(vec![
        json!({"tag_name":"v0.9.0","draft":false,"prerelease":false}),
    ]);
    f.system.comparison.replace("identical".into());
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    let error = release.pin(None).unwrap_err().to_string();
    assert!(error.contains("nothing new since v0.9.0"), "{error}");
    assert!(release.journal().unwrap().commit.is_none());
    f.system.comparison.replace("ahead".into());
    assert_eq!(release.pin(None).unwrap(), f.system.commit);
    let compared = format!("repos/{REPOSITORY}/compare/v0.9.0...{}", f.system.commit);
    assert!(f.system.has_call(&["gh", "api", &compared]));
}

#[test]
fn every_release_runs_its_own_checks_on_a_temporary_branch_before_preparation() {
    let f = Fixture::new();
    f.system.dispatched.set("failure");
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    let error = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Checks ended with failure"), "{error}");
    assert!(!release.output.exists());
    assert_eq!(
        f.system.branches.borrow().get("release-checks/v1.0.0"),
        Some(&f.system.commit)
    );
    // Without android/, there's no app to build or carry.
    assert!(
        f.system
            .has_call(&["--ref", "release-checks/v1.0.0", "-f", "relay-version="])
    );
    // A rerun awaits that same run instead of starting another.
    assert!(release.execute(Stage::Publish, None).is_err());
    assert_eq!(f.system.count(&["gh", "workflow", "run"]), 1);
    // Rerunning its failed jobs passes it; the release continues and drops the branch.
    f.system.runs.borrow_mut()[1]["conclusion"] = json!("success");
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert_eq!(f.system.count(&["gh", "workflow", "run"]), 1);
    assert!(f.system.branches.borrow().is_empty());
    assert_eq!(release.prepared(None).unwrap().commit, f.system.commit);
}

#[test]
fn the_releases_checks_reuse_mains_suites_only_once_mains_run_of_the_commit_passed() {
    // Main's push run of the commit passed: the release's run names it, skipping the suites it
    // passed, and is still the run whose package the release stamps.
    let f = Fixture::new();
    f.prepare();
    assert!(
        f.system
            .has_call(&["-f", "relay-version=", "-f", "tested-run=5"])
    );
    let provenance = io::read_json(&f.release().output.join("provenance.json")).unwrap();
    assert_eq!(provenance["workflowRun"], 6);
    // Dev serves a commit while main's run is still going: the release waits for that run to
    // end, and names it once it passed.
    let f = Fixture::new();
    f.system.runs.borrow_mut()[0]["status"] = json!("in_progress");
    f.system.runs.borrow_mut()[0]["conclusion"] = Value::Null;
    f.system.ending.replace(Some(json!("success")));
    f.prepare();
    assert!(
        f.system
            .has_call(&["-f", "relay-version=", "-f", "tested-run=5"])
    );
    // Once main's run failed, before the release or while it waited, the release's run runs
    // every suite.
    for waited in [false, true] {
        let f = Fixture::new();
        if waited {
            f.system.runs.borrow_mut()[0]["status"] = json!("in_progress");
            f.system.runs.borrow_mut()[0]["conclusion"] = Value::Null;
            f.system.ending.replace(Some(json!("failure")));
        } else {
            f.system.runs.borrow_mut()[0]["conclusion"] = json!("failure");
        }
        f.prepare();
        assert_eq!(f.system.count(&["gh", "workflow", "run"]), 1);
        assert!(
            !f.system
                .calls
                .borrow()
                .iter()
                .flatten()
                .any(|arg| arg.starts_with("tested-run="))
        );
    }
}
