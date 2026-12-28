use super::*;

#[test]
fn a_dry_run_rehearses_the_release_only_path_then_leaves_no_trace_of_itself() {
    let f = Fixture::with_app(App::Changed);
    f.released(Some(&Apk::production("0.0.1", &f.previous())));
    let app = Apk::production("0.0.2", &f.system.commit);
    f.build(Some(&app));
    // Production is out of reach, and a dry run never needs it.
    f.system.health_error.set(true);
    let release = f.release();
    let result = release.execute(Stage::DryRun, None).unwrap();
    assert_eq!(result["stage"], "dry-run");
    // Its own checks ran on a branch of its own, with the inputs the release's would have.
    let tag = format!("v1.0.0-dry-{}", &f.system.commit[..8]);
    let branch = format!("release-checks/{tag}");
    assert!(f.system.has_call(&[
        "--ref",
        &branch,
        "-f",
        "relay-version=0.0.2",
        "-f",
        "tested-run=5"
    ]));
    // Their package was prepared, smoke-checked and drafted under the dry run's tag with every
    // asset, Production's app among them.
    assert!(f.system.has_call(&["--smoke-only"]));
    assert!(f.system.has_call(&["gh", "release", "create", &tag]));
    let assets = result["verified"]["draftAssets"].as_array().unwrap();
    assert_eq!(assets.len(), 8, "{assets:?}");
    assert!(assets.contains(&json!(app.asset())));
    // Then its draft and branch are gone, nothing was published, and Production was never asked.
    assert!(
        !f.system
            .listed
            .borrow()
            .iter()
            .any(|r| r["tag_name"] == tag)
    );
    assert!(f.system.branches.borrow().is_empty());
    assert!(!f.system.has_call(&["-F", "draft=false"]));
    assert!(!f.system.calls.borrow().iter().any(|c| c[0] == "ssh"));
    // Beside the release lock, nothing is left: no journal, notes or preparation.
    let left: BTreeSet<_> = fs::read_dir(&release.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        left,
        BTreeSet::from([".release.lock".into(), "dry-run".into()])
    );
    assert_eq!(
        fs::read_dir(release.directory.join("dry-run"))
            .unwrap()
            .count(),
        0
    );
    // The release then runs its own checks and publishes as though there had been no dry run.
    f.system.health_error.set(false);
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert!(f.system.has_call(&[
        "--ref",
        "release-checks/v1.0.0",
        "-f",
        "relay-version=0.0.2"
    ]));
    assert_eq!(f.system.count(&["gh", "workflow", "run"]), 2);
}

#[test]
fn a_dry_run_that_fails_midway_still_deletes_its_draft_branch_and_files() {
    for (failure, refusal) in [
        ("checks", "Checks ended with failure"),
        ("upload", "Injected upload interruption"),
    ] {
        let f = Fixture::with_a_new_app();
        if failure == "checks" {
            f.system.dispatched.set("failure");
        } else {
            f.system.fail("upload");
        }
        let release = f.release();
        let error = release
            .execute(Stage::DryRun, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(refusal), "{error}");
        // The failed checks left their branch, or the failed upload its draft: all are gone.
        assert!(f.system.has_call(&["gh", "workflow", "run"]));
        assert_eq!(
            f.system.has_call(&["gh", "release", "create"]),
            failure == "upload"
        );
        assert!(
            !f.system.listed.borrow().iter().any(|r| r["draft"] == true),
            "{failure}"
        );
        assert!(f.system.branches.borrow().is_empty(), "{failure}");
        assert_eq!(
            fs::read_dir(release.directory.join("dry-run"))
                .unwrap()
                .count(),
            0,
            "{failure}"
        );
    }
}
