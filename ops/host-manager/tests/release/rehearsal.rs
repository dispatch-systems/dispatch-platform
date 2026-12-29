use super::*;
use crate::updater::STARTS_WITHIN;

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn final_readiness_refuses_what_changed_on_production_after_the_backup() {
    for (case, message) in [
        (
            "changeStartupOnReady",
            "startup config changed after Dev rehearsal",
        ),
        ("collectionsOnReady", "Collections are running"),
        // A pending update installed: a rollback would put that one back, which never started
        // on the upgraded data.
        ("updateOnReady", "Production runs another release"),
    ] {
        let f = Fixture::migrating();
        let prepared = f.draft_after_v0_9_0();
        let release = Release {
            take_backup: true,
            ..f.release()
        };
        f.system.copy_control.borrow_mut()[case] = json!(true);
        let error = release.publish(&prepared).unwrap_err().to_string();
        assert!(error.contains(message), "{case}: {error}");
        assert!(!f.system.has_call(&["-F", "draft=false"]));
    }
}

#[test]
fn a_start_that_stops_fails_a_carry_over_or_outlasts_the_updater_is_refused() {
    let limit = STARTS_WITHIN as f64;
    let mut report = rehearsed();
    report["seconds"] = json!(limit - 0.04);
    super::super::local::started("It", &report).unwrap();
    for (field, value, message) in [
        ("stopped", json!("migration_failed"), "It stopped"),
        ("carryOverFailures", json!([true]), "carry-over failed"),
        ("carryOverFailures", Value::Null, "carry-over failed"),
        ("seconds", json!(limit), "after 40 s"),
        ("seconds", json!(-1), "after 40 s"),
        ("seconds", Value::Null, "timed no startup"),
        ("missing", Value::Null, "It stopped"),
    ] {
        let mut refused = report.clone();
        if field == "missing" {
            refused.as_object_mut().unwrap().shift_remove("stopped");
        } else {
            refused[field] = value;
        }
        let error = super::super::local::started("It", &refused)
            .unwrap_err()
            .to_string();
        assert!(error.contains(message), "{field}: {error}");
    }
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn a_backup_stands_only_once_both_releases_start_on_a_copy_of_it() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    let refused = |message: &str| {
        let error = release.backup().unwrap_err().to_string();
        assert!(error.contains(message), "{message}: {error}");
        assert!(!release.backup_path().exists());
        // The folder it ran in goes whatever happens.
        assert!(
            fs::read_dir(release.staging.clone())
                .unwrap()
                .next()
                .is_none()
        );
        assert!(release.publish(&prepared).is_err());
        assert!(!f.system.has_call(&["-F", "draft=false"]));
    };
    let reporting = |field: &str, value: Value| {
        let mut report = rehearsed();
        report[field] = value;
        report
    };
    // A copy the release stops on, says nothing sound of, or starts with a carry-over failed.
    let section = json!([{"dspId":"dsp_1","section":"routes.retention"}]);
    for (field, value, message) in [
        ("stopped", json!("migration_failed"), "sandbox failed"),
        ("migrations", json!({"platform":"bad"}), "sandbox failed"),
        ("carryOverFailures", json!({}), "sandbox failed"),
        ("carryOverFailures", section.clone(), "carry-over failed"),
    ] {
        f.system.rehearsal.replace(reporting(field, value));
        refused(message);
    }
    // Nor does leaving without an error hide that it stopped.
    f.system.copy_control.borrow_mut()["successExit"] = json!(true);
    f.system
        .rehearsal
        .replace(reporting("stopped", json!("migration_failed")));
    refused("The release stopped");
    f.system.copy_control.borrow_mut()["successExit"] = json!(false);
    f.system.rehearsal.replace(rehearsed());
    // Then the one Production runs, on the data the release upgraded, as a rollback leaves it.
    for (field, value, message) in [
        (
            "stopped",
            json!("migration_failed"),
            "rolling back would fail",
        ),
        (
            "carryOverFailures",
            section,
            "on the data this one upgraded",
        ),
    ] {
        f.system.rollback.replace(reporting(field, value));
        refused(message);
    }
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn the_release_production_runs_is_fetched_and_checked_before_production_stops() {
    let f = Fixture::migrating();
    f.draft_after_v0_9_0();
    let release = f.release();
    let refused = |message: &str| {
        let error = release.backup().unwrap_err().to_string();
        assert!(error.contains(message), "{message}: {error}");
        assert!(!f.system.calls.borrow().iter().any(|c| c[0] == "ssh"));
    };
    // GitHub's release isn't what Production runs, or attaches no runtime.
    let running = f.system.running.replace("0".repeat(64));
    refused("differs from the one Production runs");
    f.system.running.replace(running.clone());
    let assets = f.system.listed.borrow_mut()[1]["assets"].take();
    f.system.listed.borrow_mut()[1]["assets"] = json!([]);
    refused("asset missing");
    f.system.listed.borrow_mut()[1]["assets"] = assets;
    // Nor does it stop for a collection that starts during that download, or once an update
    // installed then replaced the release to go back to.
    let captured = || {
        f.system
            .calls
            .borrow()
            .iter()
            .any(|c| c[0] == "ssh" && c.last().unwrap().contains("dispatch-backend backup"))
    };
    for (case, message) in [
        ("collectionsOnDownload", "Collections are running"),
        ("updateOnDownload", "Production installed another release"),
    ] {
        f.system.copy_control.borrow_mut()[case] = json!(true);
        let error = release.backup().unwrap_err().to_string();
        assert!(error.contains(message), "{case}: {error}");
        assert!(!captured(), "{case}");
        f.system.copy_control.borrow_mut()[case] = json!(false);
        f.system.production.borrow_mut()["running"] = json!(0);
        f.system.running.replace(running.clone());
    }
    release.backup().unwrap();
    assert!(captured());
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn a_saved_backup_is_used_only_while_production_runs_what_dev_rolled_back_to_and_no_copy_is_left() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    release.backup().unwrap();
    // An interrupted check since left Production's private data on Dev.
    let left = release.staging.join("copy-interrupted");
    io::private_directory(&left).unwrap();
    let error = release.publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("Unfinished private Dev staging"), "{error}");
    fs::remove_dir(left).unwrap();
    // Production installed another release since: `--backup` takes a new one.
    let running = f.system.running.replace("0".repeat(64));
    let error = release.publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("Production runs another release"), "{error}");
    assert!(error.contains("rerun with `--backup`"), "{error}");
    let taking = Release {
        take_backup: true,
        ..f.release()
    };
    assert!(taking.require_backup(&prepared.commit).unwrap());
    // Production that doesn't answer says nothing of the backup, so it takes none.
    f.system.health_error.set(true);
    assert!(taking.require_backup(&prepared.commit).is_err());
    f.system.health_error.set(false);
    assert!(!f.system.has_call(&["-F", "draft=false"]));
    f.system.running.replace(running);
    release.publish(&prepared).unwrap();
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn a_backup_or_config_changed_since_dev_checked_it_never_publishes() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    release.backup().unwrap();
    for path in [
        "data/platform/4.txt",
        "config/platform.env",
        "config/added.env",
    ] {
        let file = f.system.snapshot.join(path);
        let original = fs::read(&file).ok();
        fs::write(
            &file,
            "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=native\nCHANGED=1\n",
        )
        .unwrap();
        let error = release.publish(&prepared).unwrap_err().to_string();
        assert!(
            error.contains("changed after Dev verification"),
            "{path}: {error}"
        );
        assert!(!f.system.has_call(&["-F", "draft=false"]));
        match original {
            Some(bytes) => fs::write(file, bytes).unwrap(),
            None => fs::remove_file(file).unwrap(),
        }
    }
    // Nor one holding a link, which Production hashes nothing behind.
    let link = f.system.snapshot.join("data/linked");
    symlink("platform", &link).unwrap();
    let error = release.publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("couldn't hash its backup"), "{error}");
    fs::remove_file(link).unwrap();
    release.backup_unchanged(&prepared).unwrap();
    // The final readiness check can consume freshness after a successful rehearsal.
    f.system.copy_control.borrow_mut()["expireOnReady"] = json!(true);
    let error = release.publish(&prepared).unwrap_err().to_string();
    assert!(error.contains("capture timestamp"), "{error}");
    assert!(!f.system.has_call(&["-F", "draft=false"]));
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn a_release_with_migrations_copies_the_backup_once_and_reports_how_both_releases_started() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    // An error Production logs at each start already holds nothing.
    let mut started = rehearsed();
    started["errors"] = json!([{"at":"2026-10-14T09:20:00Z","level":"error",
        "event":"accounts.diverged","fields":{"dspId":"dsp_1"}}]);
    f.system.rehearsal.replace(started.clone());
    let release = Release {
        take_backup: true,
        ..f.release()
    };
    let result = release.execute(Stage::Publish, None).unwrap();
    let reported = &result["upgradeRehearsal"];
    assert_eq!(
        (
            &reported["upgrade"]["migrations"],
            &reported["upgrade"]["errors"]
        ),
        (&started["migrations"], &json!([true]))
    );
    for start in ["upgrade", "rollback"] {
        let seconds = reported[start]["seconds"].as_f64().unwrap();
        assert!((0.0..STARTS_WITHIN as f64).contains(&seconds), "{start}");
    }
    // One copy to Dev; Production hashed its own before it was last found ready.
    let calls = f.system.calls.borrow();
    let on_production = |words: &str| {
        let found: Vec<_> = (0..calls.len())
            .filter(|n| calls[*n][0] == "ssh" && calls[*n].last().unwrap().contains(words))
            .collect();
        found
    };
    let published = calls
        .iter()
        .position(|c| c.iter().any(|word| word == "draft=false"))
        .unwrap();
    let copied = on_production("exec tar -cf -");
    assert_eq!(copied.len(), 1);
    let hashed = on_production("os.walk");
    assert_eq!(hashed.len(), 1);
    let ready = *on_production("production-update-failure.json")
        .last()
        .unwrap();
    assert!(copied[0] < hashed[0] && hashed[0] < ready && ready < published);
    assert!(!calls.iter().any(|c| c[0] == "scp"));
    assert_eq!(prepared.commit, f.system.commit);
}
