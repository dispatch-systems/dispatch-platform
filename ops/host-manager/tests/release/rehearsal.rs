use super::*;

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn final_readiness_refuses_late_config_changes_and_collections_after_the_export() {
    for (case, message) in [
        (
            "changeStartupOnReady",
            "startup config changed after Dev rehearsal",
        ),
        ("collectionsOnReady", "Collections are running"),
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
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn startup_exit_success_cannot_hide_a_stopped_or_malformed_report() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    release.backup().unwrap();
    f.system.copy_control.borrow_mut()["successExit"] = json!(true);
    for (field, value, message) in [
        ("stopped", json!("migration_failed"), "Dev startup stopped"),
        ("migrations", json!({"platform":"bad"}), "sandbox failed"),
        ("carryOverFailures", json!({}), "sandbox failed"),
    ] {
        let mut report = rehearsed();
        report[field] = value;
        f.system.rehearsal.replace(report);
        let error = release.rehearse(&prepared).unwrap_err().to_string();
        assert!(error.contains(message), "{field}: {error}");
        assert!(!release.output.join("upgrade-rehearsal.json").exists());
    }
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn a_changed_backup_or_config_and_legacy_rehearsal_never_supply_cached_proof() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    release.backup().unwrap();
    // Old Production receipts are not Dev proof: a real failed local startup must refuse.
    io::write_json(
        &release.output.join("upgrade-rehearsal.json"),
        &json!({"commit":prepared.commit,"runtimeDigest":prepared.runtime_digest,
            "backup":"/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0"}),
    )
    .unwrap();
    f.system.rehearsal.borrow_mut()["carryOverFailures"] = json!([true]);
    assert!(
        release
            .rehearse(&prepared)
            .unwrap_err()
            .to_string()
            .contains("carry-over")
    );
    f.system.rehearsal.replace(rehearsed());
    release.rehearse(&prepared).unwrap();
    release.rehearse(&prepared).unwrap(); // genuine cache reuse
    let receipt = release.output.join("upgrade-rehearsal.json");
    let original = io::read_json(&receipt).unwrap();
    let mut mismatched = original.clone();
    mismatched["binding"]["archiveSha256"] = json!("0".repeat(64));
    io::write_json(&receipt, &mismatched).unwrap();
    let refused = release
        .revalidate_rehearsal(&prepared)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("No matching Dev startup proof"),
        "{refused}"
    );
    io::write_json(&receipt, &original).unwrap();
    for path in ["data/platform/4.txt", "config/platform.env"] {
        let file = f.system.snapshot.join(path);
        let original = fs::read(&file).unwrap();
        fs::write(
            &file,
            if path.ends_with(".env") {
                "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=native\nCHANGED=1\n"
            } else {
                "changed"
            },
        )
        .unwrap();
        f.snapshot_manifest();
        let error = release
            .revalidate_rehearsal(&prepared)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("changed after Dev verification"),
            "{path}: {error}"
        );
        assert!(!f.system.has_call(&["-F", "draft=false"]));
        fs::write(file, original).unwrap();
        f.snapshot_manifest();
    }
    release.revalidate_rehearsal(&prepared).unwrap();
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
fn migrations_publish_only_once_a_copy_of_productions_backup_starts_under_the_release() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    release.backup().unwrap();
    let calls = || f.system.calls.borrow().clone();
    let at = |calls: &[Vec<String>], found: &dyn Fn(&[String]) -> bool| {
        calls.iter().position(|c| found(c))
    };
    let rehearsal = |c: &[String]| c[0] == "/usr/bin/bwrap" && c.last().unwrap() == "upgrade";
    let rehearsals = || calls().iter().filter(|c| rehearsal(c)).count();
    let published = |c: &[String]| c.iter().any(|word| word == "draft=false");
    let logged = |event: &str, fields: Value| json!([{"at":"2026-10-14T09:20:00Z","level":"error","event":event,"fields":fields}]);
    // A copy that stops on a migration, or that starts with a carry-over failed, holds
    // publication, naming what failed, and the folder it ran in goes, as it does whatever
    // happens.
    let mut stopped = rehearsed();
    stopped["stopped"] = json!("migration_failed");
    stopped["errors"] = logged(
        "storage.migration_failed",
        json!({"kind":"dsp","id":2,"name":"accounts"}),
    );
    let mut carried = rehearsed();
    let section = json!({"dspId":"dsp_1","section":"routes.retention","error":"operation_failed"});
    carried["carryOverFailures"] = json!([section]);
    carried["errors"] = logged("settings.carry_over_failed", section);
    for (report, named) in [(stopped, "sandbox failed"), (carried, "carry-over failed")] {
        f.system.rehearsal.replace(report);
        let refused = release.publish(&prepared).unwrap_err().to_string();
        assert!(refused.contains(named), "{named}: {refused}");
        assert!(
            fs::read_dir(release.staging.clone())
                .unwrap()
                .next()
                .is_none()
        );
        assert!(!release.output.join("upgrade-rehearsal.json").exists());
    }
    let tried = calls();
    assert!(at(&tried, &published).is_none());
    assert!(!tried.iter().any(|c| c[0] == "scp"));
    // One that starts, though it logs an error Production logs at each start already, lets it
    // publish once Production, checked again after it, can take it; it isn't rehearsed again
    // for the same commit and backup, and the release's result reports it.
    let mut started = rehearsed();
    started["errors"] = logged("accounts.diverged", json!({"dspId":"dsp_1"}));
    f.system.rehearsal.replace(started.clone());
    release.publish(&prepared).unwrap();
    let done = calls();
    let checked = done.iter().rposition(|c| {
        c[0] == "ssh" && c.last().unwrap().contains("production-update-failure.json")
    });
    assert!(done.iter().rposition(|c| rehearsal(c)) < checked);
    assert!(checked < at(&done, &published));
    let exported = done
        .iter()
        .rposition(|c| c[0] == "ssh" && c.last().unwrap().contains("exec tar -cf -"));
    assert!(
        exported < checked,
        "the final readiness must follow every backup export"
    );
    release.rehearse(&prepared).unwrap();
    assert_eq!(rehearsals(), 3);
    let result = release.execute(Stage::Publish, None).unwrap();
    let reported = &result["upgradeRehearsal"];
    assert_eq!(
        (&reported["migrations"], &reported["errors"]),
        (&started["migrations"], &json!([true]))
    );
    assert_eq!(
        reported["binding"]["backup"],
        "/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0"
    );
}
