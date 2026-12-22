use super::*;

#[test]
fn interrupted_preparation_is_atomic_and_retries_without_overwriting_assets() {
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    release.record_commit(&f.system.commit).unwrap();
    f.system.fail("download");
    assert!(release.prepare(&f.system.commit).is_err());
    assert!(!release.output.exists());
    assert_eq!(
        release.journal().unwrap().commit.as_deref(),
        Some(f.system.commit.as_str())
    );
    let recovered = f.prepare();
    let bytes = fs::read(release.output.join("provenance.json")).unwrap();
    f.system.calls.borrow_mut().clear();
    assert_eq!(
        release.prepare(&f.system.commit).unwrap().runtime_digest,
        recovered.runtime_digest
    );
    assert!(f.system.calls.borrow().is_empty());
    assert_eq!(
        fs::read(release.output.join("provenance.json")).unwrap(),
        bytes
    );
    assert_eq!(
        release.output.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[test]
fn corrupt_saved_assets_and_incomplete_legacy_directories_stop_without_deletion() {
    let f = Fixture::new();
    let release = f.release();
    f.prepare();
    for name in [
        "dispatch-platform-1.0.0.tar.gz",
        "release.json",
        "provenance.json",
        "dispatch-build.tar.gz",
        "attestation.sigstore.jsonl",
        "SHA256SUMS",
        "relay.json",
    ] {
        let original = fs::read(release.output.join(name)).unwrap();
        fs::write(release.output.join(name), "corrupted").unwrap();
        assert!(release.prepare(&f.system.commit).is_err());
        assert_eq!(
            fs::read_to_string(release.output.join(name)).unwrap(),
            "corrupted"
        );
        fs::write(release.output.join(name), original).unwrap();
        // Each case starts from the verified baseline, without losing its isolation.
        release.prepared(None).unwrap();
    }
    let f = Fixture::new();
    let release = f.release();
    io::private_directory(&release.output).unwrap();
    fs::write(release.output.join("private-sentinel"), "preserved").unwrap();
    assert!(release.prepare(&f.system.commit).is_err());
    assert!(release.output.join("private-sentinel").is_file());
}

#[test]
fn preparation_rejects_expired_or_mismatched_artifacts_and_linked_saved_files() {
    let f = Fixture::new();
    let release = f.release();
    f.system.artifact.borrow_mut()["expired"] = json!(true);
    assert!(release.prepare(&f.system.commit).is_err());
    assert!(!release.output.exists());
    f.system.artifact.borrow_mut()["expired"] = json!(false);
    f.system.artifact.borrow_mut()["digest"] = json!(format!("sha256:{}", "0".repeat(64)));
    assert!(release.prepare(&f.system.commit).is_err());
    assert!(!release.output.exists());
    let f = Fixture::new();
    let release = f.release();
    f.prepare();
    fs::rename(
        release.output.join("SHA256SUMS"),
        release.directory.join("outside"),
    )
    .unwrap();
    symlink(
        release.directory.join("outside"),
        release.output.join("SHA256SUMS"),
    )
    .unwrap();
    assert!(release.prepared(None).is_err());
}

#[test]
fn partial_uploads_and_lost_draft_creation_responses_resume_without_duplicates() {
    for failure in ["create-draft", "upload"] {
        let f = Fixture::new();
        let prepared = f.prepare();
        let release = f.release();
        release.smoke(&prepared).unwrap();
        f.system.fail(failure);
        assert!(release.ensure_draft(&prepared).is_err());
        assert!(!release.output.join("draft-verification.json").exists());
        release.ensure_draft(&prepared).unwrap();
        assert_eq!(
            f.system.listed.borrow()[0]["assets"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        assert!(!f.system.has_call(&["PATCH"]));
        let calls = f.system.calls.borrow();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.starts_with(&["gh".into(), "release".into(), "create".into()]))
                .count(),
            1
        );
        assert!(!calls.iter().flatten().any(|a| a == "--clobber"));
    }
}

#[test]
fn delayed_draft_visibility_is_awaited_before_uploading() {
    let f = Fixture::new();
    let prepared = f.prepare();
    f.system.hide_release_once.set(true);
    f.release().ensure_draft(&prepared).unwrap();
    assert!(f.system.elapsed.get() >= Duration::from_secs(3));
    assert_eq!(
        f.system.listed.borrow()[0]["assets"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert!(!f.system.has_call(&["PATCH"]));
}

#[test]
fn conflicting_uploads_or_wrong_tags_never_publish() {
    let f = Fixture::new();
    let prepared = f.draft();
    let release = f.release();
    let baseline = f.system.listed.borrow().clone();
    for corruption in ["digest", "size", "state", "extra", "target", "tag"] {
        *f.system.listed.borrow_mut() = baseline.clone();
        f.system.wrong_tag.set(false);
        match corruption {
            "digest" => {
                f.system.listed.borrow_mut()[0]["assets"][0]["digest"] = json!("sha256:bad")
            }
            "size" => f.system.listed.borrow_mut()[0]["assets"][0]["size"] = json!(0),
            "state" => f.system.listed.borrow_mut()[0]["assets"][0]["state"] = json!("starter"),
            "extra" => {
                let extra = f.system.listed.borrow()[0]["assets"][0].clone();
                f.system.listed.borrow_mut()[0]["assets"]
                    .as_array_mut()
                    .unwrap()
                    .push(extra);
            }
            "target" => f.system.listed.borrow_mut()[0]["target_commitish"] = json!("b".repeat(40)),
            _ => f.system.wrong_tag.set(true),
        }
        f.system.calls.borrow_mut().clear();
        assert!(release.publish(&prepared).is_err(), "{corruption}");
        assert!(!f.system.has_call(&["PATCH"]));
    }
}

#[test]
fn publication_response_loss_and_production_failure_resume_without_republishing_or_smoking() {
    for failure in ["publication", "health", "assets"] {
        let f = Fixture::new();
        f.draft();
        let release = f.release();
        if failure == "publication" {
            f.system.fail("publication");
        } else if failure == "health" {
            f.system.unhealthy.set(true);
        } else {
            f.system.asset_error.set(true);
        }
        assert!(release.execute(Stage::Publish, None).is_err());
        assert_eq!(f.system.listed.borrow()[0]["draft"], false);
        assert!(!release.journal().unwrap().complete);
        f.system.unhealthy.set(false);
        f.system.asset_error.set(false);
        f.system.calls.borrow_mut().clear();
        assert_eq!(
            release.execute(Stage::Publish, None).unwrap()["stage"],
            "complete"
        );
        assert!(!f.system.has_call(&["PATCH"]));
        assert!(!f.system.has_call(&["--smoke-only"]));
        assert!(!f.system.has_call(&["gh", "workflow", "run"]));
    }
}

#[test]
fn smoke_failure_stops_draft_creation() {
    let f = Fixture::new();
    let release = f.release();
    f.system.fail("smoke");
    assert!(release.execute(Stage::Publish, None).is_err());
    assert!(release.output.is_dir());
    assert!(f.system.listed.borrow().is_empty());
    assert!(!release.output.join("smoke-verification.json").exists());
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux, which refuses to run a file open for writing (ETXTBSY)"
)]
fn staged_smoke_executables_tolerate_a_briefly_inherited_writable_descriptor() {
    let mut executable = tempfile::NamedTempFile::new().unwrap();
    executable.write_all(b"#!/bin/sh\nprintf ready\n").unwrap();
    executable
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o700))
        .unwrap();
    let inherited = executable.as_file().try_clone().unwrap();
    let executable = executable.into_temp_path();
    assert_eq!(
        std::process::Command::new(&executable)
            .spawn()
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ETXTBSY)
    );
    let release_descriptor = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(inherited);
    });
    let result = Native.command(&[executable.to_str().unwrap()], None, 2, None);
    release_descriptor.join().unwrap();
    assert_eq!(result.unwrap(), b"ready");
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "requires Linux, which refuses to run a file open for writing (ETXTBSY)"
)]
fn busy_executable_retry_respects_the_command_deadline() {
    let mut executable = tempfile::NamedTempFile::new().unwrap();
    executable.write_all(b"#!/bin/sh\nexit 0\n").unwrap();
    executable
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o700))
        .unwrap();
    let error = Native
        .command(&[executable.path().to_str().unwrap()], None, 0, None)
        .unwrap_err()
        .to_string();
    assert!(
        error.ends_with(&std::io::Error::from_raw_os_error(libc::ETXTBSY).to_string()),
        "{error}"
    );
}

#[test]
fn the_release_publishes_its_own_checks_build_under_its_own_version() {
    let f = Fixture::new();
    let built = f.build(None);
    let prepared = f.prepare();
    let release = f.release();
    // Main's push run passed, yet only the run the release dispatched counts, and its build is
    // the one stamped: main's is never downloaded.
    assert_eq!(f.system.count(&["gh", "workflow", "run"]), 1);
    let provenance = io::read_json(&release.output.join("provenance.json")).unwrap();
    assert_eq!(provenance["workflowRun"], 6);
    assert_eq!(provenance["artifactId"], 31);
    assert!(
        !f.system
            .has_call(&[&format!("repos/{REPOSITORY}/actions/artifacts/30/zip")])
    );
    let manifest: artifact::Manifest =
        serde_json::from_value(io::read_json(&release.output.join("release.json")).unwrap())
            .unwrap();
    assert_eq!(manifest.version, "1.0.0");
    assert_eq!(manifest.files, built.files);
    assert_eq!(manifest.digest, prepared.runtime_digest);
    assert_ne!(manifest.digest, built.digest);
    let unpacked = f.temp.path().join("unpacked");
    artifact::unpack(
        &release.output.join("dispatch-platform-1.0.0.tar.gz"),
        &unpacked,
    )
    .unwrap();
    assert_eq!(
        artifact::verify(&unpacked, Some(&f.system.commit)).unwrap(),
        manifest
    );
}

#[test]
fn preparation_requires_dev_to_serve_the_commit() {
    let f = Fixture::new();
    f.system.dev.replace("b".repeat(40));
    let release = f.release();
    let error = release.prepare(&f.system.commit).unwrap_err().to_string();
    assert!(error.contains("Dev is not serving"), "{error}");
    assert!(!release.output.exists());
    // Dev runs main's build of the commit, never the release's, whose digest differs.
    f.system.dev.replace(f.system.commit.clone());
    assert_eq!(
        release.prepare(&f.system.commit).unwrap().commit,
        f.system.commit
    );
}
