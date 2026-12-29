use super::*;

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn migrations_publish_only_after_a_recent_production_backup_that_restores() {
    let f = Fixture::migrating();
    let prepared = f.draft_after_v0_9_0();
    let release = f.release();
    let published = || f.system.has_call(&["-F", "draft=false"]);
    let refused = release.publish(&prepared).unwrap_err().to_string();
    assert!(refused.contains("(dsp migration 2 accounts)"), "{refused}");
    assert!(refused.contains("rerun with `--backup`"), "{refused}");
    assert!(!published());
    // A backup whose restored databases don't all check out proves nothing.
    f.system.restorable.set(false);
    let failed = run(
        &[
            "backup",
            "1.0.0",
            "--root",
            f.root.to_str().unwrap(),
            "--releases",
            release.directory.to_str().unwrap(),
            "--dev-origin",
            DEV,
            "--production-origin",
            PRODUCTION,
        ]
        .map(String::from),
        &f.system,
    )
    .unwrap_err();
    assert!(failed.to_string().contains("integrity"), "{failed}");
    assert!(release.publish(&prepared).is_err());
    assert!(!published());
    // One that restores lets it publish, while it's recent.
    f.system.restorable.set(true);
    let backup = release.backup().unwrap();
    assert_eq!(backup["databases"], 4);
    let receipt = release.directory.join(".v1.0.0-backup.json");
    let mut recorded = io::read_json(&receipt).unwrap();
    recorded["proof"]["takenAt"] = json!(f.system.now() - 7.0 * 3600.0);
    io::write_json(&receipt, &recorded).unwrap();
    let stale = release.publish(&prepared).unwrap_err().to_string();
    assert!(stale.contains("older than six hours"), "{stale}");
    release.backup().unwrap();
    release.publish(&prepared).unwrap();
    assert!(published());
    // No candidate is uploaded and no restored-copy work is sent to Production.
    let calls = f.system.calls.borrow();
    assert!(calls.iter().any(|c| {
        let script = c.last().unwrap();
        c[0] == "ssh" && script.contains("systemctl --user stop dispatch-production.service")
            && script.contains("systemctl --user start dispatch-production.service dispatch-production-update.timer")
            && script.contains("EXIT")
    }));
    assert!(!calls.iter().any(|c| c[0] == "scp"));
    assert!(
        calls
            .iter()
            .any(|c| c[0] == "/usr/bin/bwrap" && c.last().unwrap() == "/check.py")
    );
    assert!(calls.iter().filter(|c| c[0] == "ssh").all(|c| {
        let script = c.last().unwrap();
        !script.contains(" restore ")
            && !script.contains("upgrade-check")
            && !script.contains("integrity_check")
    }));
    assert!(
        fs::read_dir(release.staging.clone())
            .unwrap()
            .next()
            .is_none()
    );
    let recorded = io::read_json(&receipt).unwrap();
    assert_eq!(recorded["format"], 3);
    assert_eq!(recorded["executor"], "dispatch-dev");
    assert_eq!(recorded["commit"], prepared.commit);
    assert_eq!(recorded["archiveSha256"], prepared.archive_sha256);
    assert_eq!(recorded["proof"]["takenAt"], f.system.now());
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn publishing_with_backup_backs_production_up_once_it_can_take_the_release() {
    let f = Fixture::migrating();
    f.draft_after_v0_9_0();
    let release = Release {
        take_backup: true,
        ..f.release()
    };
    let backed_up =
        || {
            f.system.calls.borrow().iter().position(|c| {
                c[0] == "ssh" && c.last().unwrap().contains("dispatch-backend backup")
            })
        };
    // Never while a collection runs, which stopping Production for the copy would interrupt.
    f.system.production.borrow_mut()["running"] = json!(1);
    let refused = release
        .execute(Stage::Publish, None)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("Collections are running"), "{refused}");
    assert_eq!(backed_up(), None);
    // Once it finished, under the lock the release holds, which kept `release backup` out, and
    // before publication; the result names it.
    f.system.production.borrow_mut()["running"] = json!(0);
    let result = release.execute(Stage::Publish, None).unwrap();
    assert_eq!(result["stage"], "complete");
    assert_eq!(
        result["backup"],
        json!({"destination":BACKED_UP,
            "databases":4})
    );
    let published = f
        .system
        .calls
        .borrow()
        .iter()
        .position(|c| c.contains(&"draft=false".into()));
    assert!(backed_up().unwrap() < published.unwrap());
}

#[test]
fn a_release_without_migrations_needs_no_backup_or_rehearsal() {
    let f = Fixture::new();
    let prepared = f.draft_after_v0_9_0();
    f.release().publish(&prepared).unwrap();
    assert!(!f.system.calls.borrow().iter().any(|c| {
        let script = c.last().unwrap();
        c[0] == "scp"
            || (c[0] == "ssh"
                && (script.contains("dispatch-backend backup") || script.contains("upgrade-check")))
    }));
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn backup_receipts_bind_dev_candidate_and_original_capture_time() {
    let f = Fixture::migrating();
    f.released(None);
    let prepared = f.prepare();
    let release = f.release();
    release.backup().unwrap();
    let mut changed_candidate: Provenance =
        serde_json::from_value(serde_json::to_value(&prepared).unwrap()).unwrap();
    changed_candidate.archive_sha256 = "0".repeat(64);
    let error = release
        .dev_copy(BACKED_UP, &changed_candidate, f.temp.path())
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("candidate changed after preparation"),
        "{error}"
    );
    let baseline = io::read_json(&release.backup_path()).unwrap();
    for (field, value) in [
        ("format", json!(2)),
        ("executor", json!("dispatch-production")),
        ("version", json!("0.9.0")),
        ("commit", json!("b".repeat(40))),
        ("runtimeDigest", json!("0".repeat(64))),
        ("archiveSha256", json!("0".repeat(64))),
        ("destination", json!("/tmp/../backup-before-v1.0.0")),
    ] {
        let mut changed = baseline.clone();
        changed[field] = value;
        io::write_json(&release.backup_path(), &changed).unwrap();
        assert!(release.checked_backup(&prepared).is_err(), "{field}");
    }
    // Nor one whose saved startups don't prove both releases start.
    for (start, field, value) in [
        ("upgrade", "stopped", json!("migration_failed")),
        ("upgrade", "seconds", json!(40.0)),
        ("rollback", "seconds", json!(-1.0)),
        ("rollback", "carryOverFailures", json!([true])),
        ("rollback", "", Value::Null),
    ] {
        let mut changed = baseline.clone();
        if field.is_empty() {
            changed["proof"][start] = value;
        } else {
            changed["proof"][start][field] = value;
        }
        io::write_json(&release.backup_path(), &changed).unwrap();
        assert!(
            release.checked_backup(&prepared).is_err(),
            "{start} {field}"
        );
    }
    for offset in [-1.0, 6.0 * 3600.0 + 1.0] {
        let mut changed = baseline.clone();
        changed["proof"]["takenAt"] = json!(f.system.now() - offset);
        io::write_json(&release.backup_path(), &changed).unwrap();
        let error = release.checked_backup(&prepared).err().unwrap().to_string();
        assert!(error.contains("capture timestamp"), "{error}");
    }
    // Exactly six hours is still valid; verification never resets capture time.
    io::write_json(&release.backup_path(), &baseline).unwrap();
    f.system.elapsed.set(Duration::from_secs(6 * 3600));
    release.checked_backup(&prepared).unwrap();
    f.system.elapsed.set(Duration::from_secs(6 * 3600 + 1));
    assert!(release.checked_backup(&prepared).is_err());
}
