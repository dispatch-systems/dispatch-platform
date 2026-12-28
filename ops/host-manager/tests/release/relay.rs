use super::*;

/// The names of the assets the release's GitHub record lists.
fn attached(f: &Fixture) -> Vec<String> {
    f.system.listed.borrow()[0]["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|asset| io::text(asset, "name"))
        .collect()
}

#[test]
fn a_first_app_is_0_0_1_built_by_the_releases_checks_and_attached_with_its_record() {
    let f = Fixture::with_app(App::Unchanged);
    f.released(None);
    let app = Apk::production("0.0.1", &f.system.commit);
    f.build(Some(&app));
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert!(f.system.has_call(&["-f", "relay-version=0.0.1"]));
    let names = attached(&f);
    assert_eq!(names.len(), 8, "{names:?}");
    assert!(names.contains(&"relay.json".into()) && names.contains(&app.asset()));
    // What's attached is the package's own record and Production's APK.
    let record: Value =
        serde_json::from_slice(&fs::read(release.output.join("relay.json")).unwrap()).unwrap();
    assert_eq!(record["production"], app.entry);
    assert_eq!(
        fs::read(release.output.join(app.asset())).unwrap(),
        app.bytes
    );
    assert_eq!(
        fs::read_to_string(release.output.join("notes.md")).unwrap(),
        "- DSP Dispatch: Relay 0.0.1.\n\n## General\n\n- Accepted.\n\nIncludes [#8](https://github.com/dispatch-systems/dispatch-platform/pull/8).\n"
    );
}

#[test]
fn a_release_without_app_changes_carries_the_last_released_app() {
    // Markdown in android/ isn't part of the app: phones aren't sent an update for it.
    let f = Fixture::with_app(App::Notes);
    let last = Apk::production("0.0.1", &f.previous());
    f.released(Some(&last));
    f.build(Some(&last));
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    assert_eq!(
        release.execute(Stage::Publish, None).unwrap()["stage"],
        "complete"
    );
    assert!(!f.system.has_call(&["gh", "workflow", "run"]));
    let names = attached(&f);
    assert!(names.contains(&"relay.json".into()) && names.contains(&last.asset()));
    let notes = fs::read_to_string(release.output.join("notes.md")).unwrap();
    assert!(!notes.contains("DSP Dispatch: Relay"), "{notes}");
    // Main's build carries another when an app was released since main built it: the release's
    // own checks carry the last released one.
    let f = Fixture::with_app(App::Unchanged);
    let last = Apk::production("0.0.2", &f.previous());
    f.released(Some(&last));
    f.publishes(MAINS, Some(&Apk::production("0.0.1", &f.previous())));
    f.publishes(OWN, Some(&last));
    assert_eq!(f.prepare().workflow_run, 6);
    assert!(f.system.has_call(&["-f", "relay-version="]));
    // A build of theirs carrying anything but exactly it is refused, and nothing is prepared.
    for carried in ["none", "another version", "another build"] {
        let f = Fixture::with_app(App::Unchanged);
        let last = Apk::production("0.0.1", &f.previous());
        f.released(Some(&last));
        let other = match carried {
            "none" => None,
            "another version" => Some(Apk::production("0.0.2", &f.previous())),
            _ => Some(Apk::production("0.0.1", &f.system.commit)),
        };
        f.build(other.as_ref());
        let release = f.release();
        let error = release.prepare(&f.system.commit).unwrap_err().to_string();
        assert!(
            error.contains("another DSP Dispatch: Relay"),
            "{carried}: {error}"
        );
        assert!(!release.output.exists());
    }
}

#[test]
fn the_last_released_app_is_githubs_latest_release_not_the_highest_version() {
    let f = Fixture::with_app(App::Unchanged);
    let latest = Apk::production("0.0.1", &f.previous());
    f.released(Some(&latest));
    // A higher version GitHub doesn't call the latest, as an older draft published later leaves.
    let higher = f.published("v0.9.5", Some(&Apk::production("0.0.2", &f.previous())));
    f.system.listed.borrow_mut().push(higher);
    f.build(Some(&latest));
    let release = f.release();
    release.prepare(&f.system.commit).unwrap();
    assert_eq!(
        release.app_assets(&release.output).unwrap(),
        ["relay.json".to_owned(), latest.asset()]
    );
}

#[test]
fn a_prepared_release_whose_app_a_release_since_overtook_is_never_published() {
    for (app, refusal) in [
        (App::Changed, "Relay 0.0.2 is not above 0.0.2"),
        (
            App::Unchanged,
            "The prepared release carries another DSP Dispatch: Relay",
        ),
    ] {
        let f = Fixture::with_app(app);
        let last = Apk::production("0.0.1", &f.previous());
        f.released(Some(&last));
        f.build(Some(&match app {
            App::Changed => Apk::production("0.0.2", &f.system.commit),
            _ => last,
        }));
        let release = f.release();
        io::private_directory(&release.directory).unwrap();
        release.pin(None).unwrap();
        f.prepare();
        // Another release, published while this one waited, released app 0.0.2.
        let since = f.published("v0.9.5", Some(&Apk::production("0.0.2", &f.previous())));
        f.system.latest.replace(Some(since));
        let error = release
            .execute(Stage::Publish, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(refusal), "{error}");
        assert!(!f.system.has_call(&["-F", "draft=false"]));
    }
}

#[test]
fn app_changes_release_its_next_version_as_the_release_bumps() {
    for (bump, version) in [("patch", "0.0.2"), ("minor", "0.1.0"), ("major", "1.0.0")] {
        let f = Fixture::with_app(App::Changed);
        f.released(Some(&Apk::production("0.0.1", &f.previous())));
        let app = Apk::production(version, &f.system.commit);
        f.build(Some(&app));
        let release = Release {
            bump: bump.into(),
            ..f.release()
        };
        release.prepare(&f.system.commit).unwrap();
        assert!(
            f.system
                .has_call(&["-f", &format!("relay-version={version}")])
        );
        assert_eq!(
            release.app_assets(&release.output).unwrap(),
            ["relay.json".to_owned(), app.asset()]
        );
    }
    // A build of another version, or from another commit, is refused.
    let f = Fixture::with_app(App::Changed);
    f.released(Some(&Apk::production("0.0.1", &f.previous())));
    for app in [
        Apk::production("0.0.3", &f.system.commit),
        Apk::production("0.0.2", &f.previous()),
    ] {
        f.build(Some(&app));
        let release = f.release();
        let error = release.prepare(&f.system.commit).unwrap_err().to_string();
        assert!(error.contains("lacks DSP Dispatch: Relay 0.0.2"), "{error}");
        assert!(!release.output.exists());
    }
}

#[test]
fn a_packed_app_unlike_its_entry_is_refused() {
    let f = Fixture::with_app(App::Changed);
    f.released(Some(&Apk::production("0.0.1", &f.previous())));
    // Its entry names another size, or the same size of other bytes; the package's runtime
    // manifest stays valid.
    let mut longer = Apk::production("0.0.2", &f.system.commit);
    longer.entry["size"] = json!(longer.bytes.len() + 1);
    let mut other = Apk::production("0.0.2", &f.system.commit);
    other.bytes.reverse();
    for app in [longer, other] {
        f.build(Some(&app));
        let release = f.release();
        let error = release.prepare(&f.system.commit).unwrap_err().to_string();
        assert!(
            error.contains("dsp-dispatch-relay-0.0.2.apk differs from relay.json"),
            "{error}"
        );
        assert!(!release.output.exists());
    }
}

#[test]
fn saved_app_files_unlike_the_packed_ones_stop_the_release() {
    let f = Fixture::with_app(App::Changed);
    f.released(Some(&Apk::production("0.0.1", &f.previous())));
    let app = Apk::production("0.0.2", &f.system.commit);
    f.build(Some(&app));
    let release = f.release();
    release.prepare(&f.system.commit).unwrap();
    // Each still reads as an app: only its bytes differ from what the package packed.
    let record = release.output.join("relay.json");
    let apk = release.output.join(app.asset());
    for (file, changed) in [
        (
            &record,
            fs::read_to_string(&record)
                .unwrap()
                .replace("\"versionCode\":", "\"versionCode\": 1"),
        ),
        (&apk, "another apk".to_owned()),
    ] {
        let original = fs::read(file).unwrap();
        fs::write(file, &changed).unwrap();
        let error = release.app_assets(&release.output).unwrap_err().to_string();
        assert!(error.contains("Prepared release bytes changed"), "{error}");
        fs::write(file, original).unwrap();
    }
    assert_eq!(
        release.app_assets(&release.output).unwrap(),
        ["relay.json".to_owned(), app.asset()]
    );
}

#[test]
fn the_app_version_is_decided_once_for_its_commit_and_never_at_or_below_the_last_released() {
    let f = Fixture::with_app(App::Changed);
    f.released(Some(&Apk::production("0.0.1", &f.previous())));
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    assert_eq!(release.pin(None).unwrap(), f.system.commit);
    let last = release.released_app().unwrap();
    assert_eq!(
        release
            .relay_version(&f.system.commit, last.as_ref())
            .unwrap(),
        "0.0.2"
    );
    // A rerun asks for what was decided, whatever it bumps.
    let rerun = Release {
        bump: "major".into(),
        ..f.release()
    };
    assert_eq!(
        rerun
            .relay_version(&f.system.commit, last.as_ref())
            .unwrap(),
        "0.0.2"
    );
    // Another commit is decided again.
    let later = merge_to_main(&f.root, "later");
    release.pin(Some(&later)).unwrap();
    assert_eq!(release.journal().unwrap().relay_version, None);
    // A version at or below the last released one is refused before any checks run.
    let mut journal = release.journal().unwrap();
    journal.relay_version = Some("0.0.1".into());
    release.save(&journal).unwrap();
    f.system.dev.replace(later.clone());
    let error = release.prepare(&later).unwrap_err().to_string();
    assert!(error.contains("not above 0.0.1"), "{error}");
    assert!(!f.system.has_call(&["gh", "workflow", "run"]));
}

#[test]
fn a_release_record_naming_no_release_of_its_own_is_refused() {
    let f = Fixture::with_app(App::Unchanged);
    let mut last = Apk::production("0.0.1", &f.previous());
    last.entry["asset"] = json!("../dsp-dispatch-relay-0.0.1.apk");
    f.released(Some(&last));
    let error = f.release().released_app().unwrap_err().to_string();
    assert!(error.contains("no Production build of its own"), "{error}");
}
