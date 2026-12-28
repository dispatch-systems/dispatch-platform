use super::*;

#[test]
fn legacy_cli_defaults_and_explicit_stages_are_validated_before_effects() {
    let parse = |args: &[&str]| {
        let mut args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        args.extend(["--dev-origin", DEV, "--production-origin", PRODUCTION].map(String::from));
        Options::parse(&args)
    };
    assert_eq!(
        parse(&["--root", "/checkout"]).unwrap().stage,
        Stage::Publish
    );
    assert_eq!(
        parse(&["publish", "1.0.0", "--root", "/checkout"])
            .unwrap()
            .stage,
        Stage::Publish
    );
    assert_eq!(
        parse(&["dry-run", "--root", "/checkout"]).unwrap().stage,
        Stage::DryRun
    );
    for args in [
        vec!["publish", "bad", "--root", "/checkout"],
        vec!["prepare", "--root", "/checkout"],
        vec!["--root", "/a", "--root", "/b"],
        vec!["status"],
        vec!["--root", "/a", "--bump", "bad"],
        vec!["--root", "/a", "--dev-commit", "HEAD"],
        vec!["status", "--root", "/a", "--backup"],
        vec!["backup", "1.0.0", "--root", "/a", "--after", "HEAD"],
    ] {
        assert!(parse(&args).is_err());
    }
    assert_eq!(
        parse(&["--root", "/checkout", "--commit", "HEAD"])
            .unwrap()
            .commit
            .as_deref(),
        Some("HEAD")
    );
    assert_eq!(next_version("0.0.9", "patch").unwrap(), "0.0.10");
    assert_eq!(next_version("1.4.9", "minor").unwrap(), "1.5.0");
    assert_eq!(next_version("1.4.9", "major").unwrap(), "2.0.0");
    assert!(next_version("1.0.0-dev.0", "patch").is_err());
}

#[test]
fn failed_or_pending_newer_checks_never_fall_back_to_older_success() {
    let f = Fixture::with_a_new_app();
    let prepared = f.prepare();
    let release = f.release();
    let checked = || {
        release
            .checked_source(&prepared)
            .map(|run| run["id"].clone())
    };
    assert_eq!(checked().unwrap(), 6);
    // Its run skipped the core suite: it counts only while main's push run of the commit, which
    // it named, passed it.
    f.system.runs.borrow_mut()[0]["conclusion"] = json!("failure");
    assert!(checked().is_err());
    f.system.partial.borrow_mut().clear();
    assert_eq!(checked().unwrap(), 6);
    let newer = |status: &str, conclusion: Value| {
        let mut runs = f.system.runs.borrow_mut();
        let mut newest = runs[1].clone();
        newest["id"] = json!(7);
        newest["status"] = json!(status);
        newest["conclusion"] = conclusion;
        runs.as_array_mut().unwrap().truncate(2);
        runs.as_array_mut().unwrap().push(newest);
    };
    for (status, conclusion) in [
        ("completed", json!("failure")),
        ("completed", json!("success")),
        ("in_progress", Value::Null),
    ] {
        newer(status, conclusion);
        assert!(checked().is_err(), "{status}");
    }
    newer("completed", json!("skipped"));
    assert_eq!(checked().unwrap(), 6);
    f.system.comparison.replace("diverged".into());
    assert!(checked().is_err());
    let f = Fixture::new();
    f.system.comparison.replace("diverged".into());
    assert!(f.release().prepare(&f.system.commit).is_err());
    assert!(!f.release().output.exists());
}

#[test]
fn only_the_very_build_the_checks_passed_is_published() {
    // Main's whole run went again since the release prepared: what passed is another build.
    let f = Fixture::new();
    let prepared = f.draft();
    f.build(None);
    f.system.builds.borrow_mut().get_mut(&MAINS).unwrap().0["id"] = json!(32);
    let error = f.release().publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("another build of the commit"), "{error}");
    assert!(!f.system.has_call(&["PATCH"]));
}

#[test]
fn publish_goes_from_main_to_production_and_failed_checks_hold_a_draft() {
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    fs::write(&release.notes, "Notes").unwrap();
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert_eq!(f.system.listed.borrow()[0]["draft"], false);
    assert!(
        release
            .output
            .join("deployment-verification.json")
            .is_file()
    );
    assert!(release.journal().unwrap().complete);
    // Checks that fail once the draft exists keep it a draft until they pass.
    let f = Fixture::new();
    f.draft();
    let release = f.release();
    f.system.runs.borrow_mut()[0]["conclusion"] = json!("failure");
    assert!(release.execute(Stage::Publish, None).is_err());
    assert!(!f.system.has_call(&["PATCH"]));
    f.system.runs.borrow_mut()[0]["conclusion"] = json!("success");
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
}

#[test]
fn status_is_read_only_even_for_missing_preparation() {
    let f = Fixture::new();
    let release = f.release();
    let head = git(&f.root, &["rev-parse", "HEAD"]);
    assert!(release.execute(Stage::Status, None).unwrap()["prepared"].is_null());
    assert!(!release.directory.exists());
    assert!(!f.system.has_call(&["git", "fetch"]));
    assert!(!f.system.has_call(&["PATCH"]));
    assert_eq!(git(&f.root, &["rev-parse", "HEAD"]), head);
    assert!(git(&f.root, &["status", "--porcelain"]).is_empty());
    f.prepare();
    f.system.calls.borrow_mut().clear();
    let before = fs::read(release.output.join("provenance.json")).unwrap();
    let journal = fs::read(release.journal_path()).unwrap();
    assert_eq!(
        release.execute(Stage::Status, None).unwrap()["prepared"]["valid"],
        true
    );
    assert_eq!(
        fs::read(release.output.join("provenance.json")).unwrap(),
        before
    );
    assert_eq!(fs::read(release.journal_path()).unwrap(), journal);
    assert!(!release.directory.join(".release.lock").exists());
    f.system.health_error.set(true);
    assert!(release.execute(Stage::Status, None).unwrap()["production"]["problem"].is_string());
}

#[test]
fn unpublished_releases_are_those_after_the_latest_published_one_never_published() {
    let f = Fixture::new();
    let release = f.release();
    assert!(unpublished(&release.directory, &[]).unwrap().is_empty());
    // A dry run's draft is never a release's.
    let dry = json!({"tag_name":format!("v2.0.0-dry-{}", &f.system.commit[..8]),"draft":true});
    assert!(unpublished(&release.directory, &[dry]).unwrap().is_empty());
    io::private_directory(&release.directory).unwrap();
    release.record_commit(&f.system.commit).unwrap();
    let draft = json!({"tag_name":"v2.0.0","draft":true});
    assert_eq!(
        unpublished(&release.directory, &[draft]).unwrap(),
        BTreeSet::from(["1.0.0".to_owned(), "2.0.0".to_owned()])
    );
    let published = json!({"tag_name":"v1.0.0","draft":false,"prerelease":false});
    assert!(
        unpublished(&release.directory, std::slice::from_ref(&published))
            .unwrap()
            .is_empty()
    );
    // Journals from releases that went through a release PR still read.
    let mut legacy = serde_json::to_value(release.journal().unwrap()).unwrap();
    legacy["devCommit"] = json!(f.system.commit);
    io::write_json(&release.journal_path(), &legacy).unwrap();
    let mut journal = release.journal().unwrap();
    assert_eq!(
        journal.dev_commit.as_deref(),
        Some(f.system.commit.as_str())
    );
    journal.complete = true;
    release.save(&journal).unwrap();
    assert!(unpublished(&release.directory, &[]).unwrap().is_empty());
    // A directory left from a release before the latest published one is history.
    io::private_directory(&release.directory.join("v0.0.3")).unwrap();
    assert!(
        unpublished(&release.directory, &[published])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        unpublished(&release.directory, &[]).unwrap(),
        BTreeSet::from(["0.0.3".to_owned()])
    );
}

#[test]
fn a_release_without_a_version_replaces_an_unpublished_one_unless_it_holds_the_same_commit() {
    // A rerun after a failure continues the draft it made.
    let f = Fixture::new();
    f.draft();
    f.release().record_commit(&f.system.commit).unwrap();
    assert_eq!(
        f.publish(&["--bump", "major"]).unwrap()["stage"],
        "complete"
    );
    assert_eq!(f.system.count(&["gh", "release", "create"]), 1);
    let draft = format!("repos/{REPOSITORY}/releases/9");
    assert!(
        !f.system
            .has_call(&["gh", "api", &draft, "--method", "DELETE"])
    );
    // A draft of an older commit is deleted, its files are set aside, and main's head is
    // released under its version with notes of its own.
    let f = Fixture::new();
    git(
        &f.root,
        &["tag", "v0.9.0", &format!("{}^1", f.system.commit)],
    );
    let stale = git(&f.root, &["rev-parse", "main^1"]);
    f.system.listed.replace(vec![
        json!({"id":9,"tag_name":"v1.0.0","draft":true,"prerelease":false,"target_commitish":stale,"assets":[]}),
        json!({"tag_name":"v0.9.0","draft":false,"prerelease":false}),
    ]);
    let release = f.release();
    io::private_directory(&release.output).unwrap();
    fs::write(release.output.join("provenance.json"), "{}").unwrap();
    fs::write(&release.notes, "Stale notes").unwrap();
    release.record_commit(&stale).unwrap();
    assert_eq!(
        f.publish(&["--bump", "major"]).unwrap()["stage"],
        "complete"
    );
    let deleted = format!("repos/{REPOSITORY}/releases/9");
    assert!(
        f.system
            .has_call(&["gh", "api", &deleted, "--method", "DELETE"])
    );
    let aside = release
        .directory
        .join(format!("superseded/v1.0.0-{}", &stale[..8]));
    assert_eq!(
        fs::read_to_string(aside.join("v1.0.0-notes.md")).unwrap(),
        "Stale notes"
    );
    assert!(aside.join("v1.0.0/provenance.json").is_file());
    assert!(aside.join(".v1.0.0-state.json").is_file());
    assert_eq!(
        release.journal().unwrap().commit.as_deref(),
        Some(f.system.commit.as_str())
    );
    assert!(
        !fs::read_to_string(release.output.join("notes.md"))
            .unwrap()
            .contains("Stale")
    );
}

#[test]
fn locking_prevents_overlapping_mutations() {
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(release.directory.join(".release.lock"))
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    assert!(
        release
            .execute(Stage::Publish, None)
            .unwrap_err()
            .to_string()
            .contains("Another release")
    );
    assert!(f.system.calls.borrow().is_empty());
}

#[test]
fn publishing_after_a_commit_waits_for_dev_to_serve_it_first() {
    let f = Fixture::new();
    let commit = f.system.commit.clone();
    let publish = || f.publish(&["--after", &commit, "--bump", "major"]);
    // Dev still serves another commit and waits for main's checks on this one: the wait ends
    // naming it, having only asked git whether the commit Dev serves contains it.
    let before = git(&f.root, &["commit-tree", "HEAD^{tree}", "-m", "before"]);
    f.dev(&before, "waiting_for_checks", RUNNING);
    let error = publish().unwrap_err().to_string();
    assert!(
        error.contains(&format!("Dev did not install {commit} within")),
        "{error}"
    );
    assert!(
        f.system
            .calls
            .borrow()
            .iter()
            .all(|call| call[..2] == ["git", "merge-base"])
    );
    // Once Dev serves it with the host tool already running, that tool releases it.
    f.dev(&commit, "ready", RUNNING);
    assert_eq!(publish().unwrap()["stage"], "complete");
    assert!(f.system.handover.borrow().is_empty());
}

#[test]
fn publishing_after_the_start_of_a_commit_waits_for_the_one_commit_it_starts() {
    let f = Fixture::new();
    let commit = f.system.commit.clone();
    f.dev(&commit, "ready", RUNNING);
    let publish = |given: &str| {
        f.system.calls.borrow_mut().clear();
        f.publish(&["--after", given, "--bump", "major"])
            .map_err(|error| error.to_string())
    };
    // Six hundred commits with nothing but a number, some of which start alike.
    let stream: String = (1..=600)
        .map(|n| {
            format!(
                "commit refs/heads/alike\ncommitter T <t@t> 0 +0000\ndata {}\n{n}\n\n",
                n.to_string().len()
            )
        })
        .collect();
    let mut import = std::process::Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(&f.root)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(import.wait().unwrap().success());
    let mut starts: Vec<_> = git(&f.root, &["rev-list", "alike"])
        .lines()
        .map(|line| line[..4].to_owned())
        .collect();
    starts.sort();
    let alike = starts.windows(2).find(|pair| pair[0] == pair[1]).unwrap()[0].clone();
    // A start that names no commit, or more than one, or isn't a hash, is refused before any
    // wait for Dev.
    for (given, refusal) in [
        (
            "0000000",
            "--after 0000000 names no commit Dev's checkout has".to_owned(),
        ),
        (
            &alike,
            format!("--after {alike} starts more than one commit: give more of it"),
        ),
        (
            "main",
            "--after takes a commit's hash, or its first four characters or more".to_owned(),
        ),
    ] {
        assert_eq!(publish(given), Err(refusal));
        assert!(!f.system.has_call(&["git", "merge-base"]));
    }
    // One that names one commit waits for that commit, whole: Dev serves it, and the release
    // goes on.
    assert_eq!(publish(&commit[..7]).unwrap()["stage"], "complete");
    assert!(
        f.system
            .has_call(&["git", "merge-base", "--is-ancestor", &commit])
    );
}

#[test]
fn publishing_after_a_commit_hands_the_release_to_the_host_tool_dev_installed_with_it() {
    let f = Fixture::new();
    let commit = f.system.commit.clone();
    f.dev(&commit, "ready", "the host tool main's head brings");
    assert!(f.publish(&["--after", &commit, "--bump", "major"]).is_err());
    let installed = f.root.join(".runtime/management/dispatch-host");
    let root = f.root.to_str().unwrap();
    assert_eq!(
        *f.system.handover.borrow(),
        [
            installed.to_str().unwrap(),
            "host",
            "release",
            "publish",
            "--bump",
            "major",
            "--root",
            root,
            "--dev-origin",
            DEV,
            "--production-origin",
            PRODUCTION
        ]
    );
    // The new tool does the release: this one did none of it.
    assert!(!f.system.calls.borrow().iter().any(|c| c[0] == "gh"));
}

#[test]
fn the_release_finds_gh_in_local_bin_without_a_login_shell() {
    let home = Path::new("/srv/dispatch");
    // Plain ssh's PATH lacks it; a login shell's already has it.
    assert_eq!(
        search_path(OsStr::new("/usr/bin:/bin"), home),
        Some("/srv/dispatch/.local/bin:/usr/bin:/bin".into())
    );
    assert_eq!(
        search_path(
            OsStr::new("/usr/local/bin:/srv/dispatch/.local/bin:/usr/bin"),
            home
        ),
        None
    );
}
