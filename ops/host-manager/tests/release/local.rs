use super::*;
use crate::release::local::Check;

// Each case changes one otherwise passing input at the real host/backend boundary.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn dev_checks_refuse_before_capture_or_receipt_and_clean_private_staging() {
    for (case, message) in [
        ("host", "physical dispatch-dev"),
        ("sandbox", "sandbox unavailable"),
        ("custody", "Unfinished private Dev staging"),
        ("legacyCustody", "Unfinished private Dev staging"),
        ("space", "24 GiB free"),
        ("export", "export failed"),
        ("files", "restore every file"),
        ("captureFiles", "restore every captured file"),
        ("noDatabases", "holds no database"),
        ("config", "sandbox failed"),
        ("native", "sandbox failed"),
        ("emptyMode", "sandbox failed"),
        ("runtimeMode", "sandbox failed"),
        ("fileLimit", "sandbox failed"),
        ("memoryLimit", "sandbox failed"),
        ("descriptorLimit", "sandbox failed"),
        ("content", "differs from its manifest"),
        ("link", "only regular files"),
        ("escape", "Unsafe backup export path"),
        ("large", "8 GiB input limit"),
        ("duplicate", "duplicate members"),
        ("key", "platform key is missing"),
        ("missingConfig", "startup config is missing"),
        ("format", "Unsupported backup format"),
        ("unlisted", "unlisted data"),
    ] {
        let f = Fixture::migrating();
        let prepared = f.prepare();
        let release = f.release();
        match case {
            "legacyCustody" => {
                io::private_directory(&release.directory.join(".dev-verification/leftover"))
                    .unwrap();
            }
            "space" => {
                f.system.copy_control.borrow_mut()["freeBytes"] =
                    json!(24u64 * 1024 * 1024 * 1024 - 1);
            }
            "host" => {
                f.system.host.replace("dispatch-production".into());
            }
            "sandbox" | "export" => f.system.fail(case),
            "custody" => {
                io::private_directory(&release.staging.join("leftover")).unwrap();
            }
            "files" => {
                f.system.copy_control.borrow_mut()["files"] = json!(11);
            }
            "captureFiles" => {
                f.system.copy_control.borrow_mut()["captureFiles"] = json!(11);
            }
            "noDatabases" => {
                f.system.copy_control.borrow_mut()["noDatabases"] = json!(true);
            }
            "config" => {
                fs::write(
                    f.system.snapshot.join("config/platform.env"),
                    "DISPATCH_ENVIRONMENT=preview\nDISPATCH_PROVIDER_MODE=native\n",
                )
                .unwrap();
            }
            "native" | "runtimeMode" => {
                fs::write(f.system.snapshot.join("config/platform.env"), if case == "native" {
                    "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=fixture\n"
                } else { "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=native\nNODE_ENV=development\n" }).unwrap();
            }
            // Named and left empty is no mode at all, which the server refuses too.
            "emptyMode" => {
                fs::write(
                    f.system.snapshot.join("config/platform.env"),
                    "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=\n",
                )
                .unwrap();
            }
            "fileLimit" | "memoryLimit" | "descriptorLimit" => {
                f.system.copy_control.borrow_mut()[case] = json!(true);
            }
            "content" => {
                fs::write(f.system.snapshot.join("data/platform/4.txt"), "changed").unwrap();
            }
            "link" => {
                symlink("platform.env", f.system.snapshot.join("config/linked")).unwrap();
            }
            "escape" | "large" | "duplicate" => {
                f.system.copy_control.borrow_mut()["archive"] = json!(case);
            }
            "key" => {
                fs::remove_file(f.system.snapshot.join("data/platform/platform.key")).unwrap();
                f.snapshot_manifest();
            }
            "missingConfig" => {
                fs::remove_file(f.system.snapshot.join("config/platform.env")).unwrap();
            }
            "format" => {
                let path = f.system.snapshot.join("backup.json");
                let mut value = io::read_json(&path).unwrap();
                value["format"] = json!(1);
                fs::write(path, value.to_string()).unwrap();
            }
            "unlisted" => {
                fs::write(f.system.snapshot.join("unexpected"), "extra").unwrap();
            }
            _ => unreachable!(),
        }
        let error = if [
            "config",
            "native",
            "emptyMode",
            "runtimeMode",
            "files",
            "key",
        ]
        .contains(&case)
        {
            release
                .dev_copy(
                    "/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0",
                    &prepared,
                    if ["config", "native", "emptyMode", "runtimeMode"].contains(&case) {
                        Check::Upgrade
                    } else {
                        Check::Restore
                    },
                )
                .err()
                .unwrap()
                .to_string()
        } else {
            release.backup().unwrap_err().to_string()
        };
        assert!(error.contains(message), "{case}: {error}");
        assert!(!release.backup_path().exists(), "{case}");
        if ["host", "sandbox", "custody"].contains(&case) {
            assert!(
                !f.system.calls.borrow().iter().any(|c| c[0] == "ssh"),
                "{case}"
            );
        }
        if case != "custody" && case != "host" {
            assert!(
                fs::read_dir(release.staging.clone())
                    .unwrap()
                    .next()
                    .is_none(),
                "{case}"
            );
        }
    }
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn cleanup_failure_keeps_private_custody_and_never_records_passing_evidence() {
    let f = Fixture::migrating();
    f.prepare();
    let release = f.release();
    f.system.copy_control.borrow_mut()["cleanupFail"] = json!(true);
    let result = release.backup();
    let custody = release.staging.clone();
    let left: Vec<_> = fs::read_dir(&custody)
        .unwrap()
        .map(|v| v.unwrap().path())
        .collect();
    let receipt = release.backup_path().exists();
    let retry = release.dev_preflight();
    // Restore access to these listed synthetic fixtures even when an assertion will fail.
    for path in &left {
        if path.join("input").exists() {
            fs::set_permissions(path.join("input"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::remove_dir_all(path).unwrap();
    }
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Dev cleanup failed")
    );
    assert!(!receipt);
    assert_eq!(left.len(), 1);
    assert!(
        retry
            .unwrap_err()
            .to_string()
            .contains("Unfinished private Dev staging")
    );
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn dev_rehearsal_accepts_files_above_the_previous_limit() {
    let f = Fixture::migrating();
    let prepared = f.prepare();
    f.system.copy_control.borrow_mut()["largeFile"] = json!(true);
    f.release()
        .dev_copy(
            "/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0",
            &prepared,
            Check::Upgrade,
        )
        .unwrap();
}

// A Production config that names no provider mode starts on its real providers, so its
// rehearsal goes on as one that names them does.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux Bubblewrap namespaces"
)]
fn dev_rehearsal_takes_a_config_that_names_no_provider_mode() {
    let f = Fixture::migrating();
    let prepared = f.prepare();
    fs::write(
        f.system.snapshot.join("config/platform.env"),
        "DISPATCH_ENVIRONMENT=production\n",
    )
    .unwrap();
    f.release()
        .dev_copy(
            "/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0",
            &prepared,
            Check::Upgrade,
        )
        .unwrap();
}
