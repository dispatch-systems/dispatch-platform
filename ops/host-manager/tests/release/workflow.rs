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
fn a_release_with_a_new_app_runs_its_own_checks_on_a_temporary_branch_before_preparation() {
    let f = Fixture::with_a_new_app();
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
    assert!(f.system.has_call(&[
        "--ref",
        "release-checks/v1.0.0",
        "-f",
        "relay-version=0.0.2"
    ]));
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
    let f = Fixture::with_a_new_app();
    assert_eq!(f.prepare().workflow_run, 6);
    let reused = ["-f", "relay-version=0.0.2", "-f", "tested-run=5"];
    assert!(f.system.has_call(&reused));
    // Dev serves a commit while main's run is still going: the release waits for that run to
    // end, and names it once it passed.
    let f = Fixture::with_a_new_app();
    f.mains_run_ends("success");
    f.prepare();
    assert!(f.system.has_call(&reused));
    // Once main's run failed, before the release or while it waited, the release's run runs
    // every suite.
    for waited in [false, true] {
        let f = Fixture::with_a_new_app();
        if waited {
            f.mains_run_ends("failure");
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

#[test]
fn a_release_drafts_mains_build_while_its_run_goes_on_and_publishes_only_once_it_passed() {
    let f = Fixture::new();
    f.mains_run_ends("failure");
    let release = f.release();
    let error = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Checks ended with failure"), "{error}");
    // The draft was whole before the run ended, and Production was never asked.
    assert!(release.output.join("draft-verification.json").is_file());
    assert_eq!(f.system.listed.borrow()[0]["draft"], true);
    assert!(!f.system.calls.borrow().iter().any(|c| c[0] == "ssh"));
    // Its failed jobs pass when run again: the release publishes what it drafted.
    f.mains_run_ends("success");
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert_eq!(f.system.count(&["gh", "release", "create"]), 1);
    assert!(!f.system.has_call(&["gh", "workflow", "run"]));
    // Nor is Production stopped for a backup before the run passed: neither for the one
    // `--backup` takes, nor for one taken by itself.
    let f = Fixture::migrating();
    f.mains_run_ends("failure");
    let prepared = f.draft_after_v0_9_0();
    let release = Release {
        take_backup: true,
        ..f.release()
    };
    assert!(release.require_backup(&prepared.commit).unwrap());
    let error = release.publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("Checks ended with failure"), "{error}");
    f.mains_run_ends("failure");
    let error = release
        .execute(Stage::Backup, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Checks ended with failure"), "{error}");
    assert!(!f.system.calls.borrow().iter().any(|c| c[0] == "ssh"));
}

#[test]
fn a_draft_of_mains_build_resumed_after_its_audit_is_prepared_again_from_its_own_checks() {
    let f = Fixture::new();
    assert_eq!(f.draft_after_v0_9_0().workflow_run, 5);
    f.system.elapsed.set(Duration::from_secs(24 * 60 * 60 + 1));
    let release = f.release();
    let error = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("over a day ago"), "{error}");
    assert_eq!(f.system.count(&["-F", "draft=false"]), 0);
    // A new release takes its place, of the same commit and version, with the notes written
    // for it since.
    fs::write(&release.notes, "Notes for this retry\n").unwrap();
    assert_eq!(
        f.publish(&["--bump", "major"]).unwrap()["stage"],
        "complete"
    );
    let prepared = release.prepared(None).unwrap();
    assert_eq!(prepared.commit, f.system.commit);
    assert_eq!(prepared.workflow_run, 6);
    let notes = fs::read_to_string(release.output.join("notes.md")).unwrap();
    assert!(notes.contains("Notes for this retry"), "{notes}");
    // One from the release's own checks keeps what it prepared, however old.
    let f = Fixture::with_a_new_app();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Release notes\n").unwrap();
    f.system.production.borrow_mut()["free"] = json!(0);
    assert!(release.execute(Stage::Publish, None).is_err());
    f.system.production.borrow_mut()["free"] = json!(50u64 << 30);
    f.system.elapsed.set(Duration::from_secs(24 * 60 * 60 + 1));
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert_eq!(f.system.count(&["gh", "workflow", "run"]), 1);
}

#[test]
fn a_release_runs_its_own_checks_when_mains_build_cannot_ship_as_it_is() {
    for reason in ["audited too long ago", "gone", "not the build Dev runs"] {
        let f = Fixture::new();
        match reason {
            "audited too long ago" => {
                f.system.elapsed.set(Duration::from_secs(24 * 60 * 60 + 1));
            }
            "gone" => {
                f.system.builds.borrow_mut().get_mut(&MAINS).unwrap().0["expired"] = json!(true);
            }
            _ => {
                f.system.dev_release.replace("0".repeat(64));
            }
        }
        assert_eq!(f.prepare().workflow_run, 6, "{reason}");
        // Main's run still passed the commit's suites, so the release's own skips them.
        assert!(
            f.system
                .has_call(&["-f", "relay-version=", "-f", "tested-run=5"])
        );
    }
}
