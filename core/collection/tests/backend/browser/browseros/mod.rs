use super::*;
#[test]
fn a_failed_start_names_the_workers_own_reason() {
    assert_eq!(
        start_failure(Some(&json!({"error":"browser_display_failed"})), ""),
        "browser_display_failed"
    );
    assert_eq!(start_failure(None, ""), "worker exited before reporting");
    // When the worker never reports, the sandbox's own complaint explains why.
    assert_eq!(
        start_failure(None, "bwrap: setting up uid map: Permission denied"),
        "worker exited before reporting: bwrap: setting up uid map: Permission denied"
    );
    // A worker that did report is the authority; the sandbox's echo of it adds nothing.
    assert_eq!(
        start_failure(
            Some(&json!({"error":"browser_lost"})),
            "core.failed browser_lost"
        ),
        "browser_lost"
    );
    // An unexpected frame is kept, bounded, rather than replaced by a generic failure.
    assert_eq!(
        start_failure(Some(&json!({"ready":false})), ""),
        "unexpected frame {\"ready\":false}"
    );
    assert_eq!(
        start_failure(
            Some(&json!({"error":"browser_lost","detail":"bwrap: no permission"})),
            ""
        ),
        "browser_lost: bwrap: no permission"
    );
    assert_eq!(
        start_failure(Some(&json!({"error":""})), ""),
        "unexpected frame {\"error\":\"\"}"
    );
    assert_eq!(
        start_failure(Some(&json!({"error":"x".repeat(400)})), "").len(),
        400
    );
    assert!(start_failure(Some(&json!({"note":"y".repeat(400)})), "").len() <= 200);
}
#[test]
fn an_executable_anyone_else_could_replace_is_never_run() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("browseros");
    fs::write(&path, "").unwrap();
    let trusted = |mode, root_owned| {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        sandbox::trusted(&path, root_owned).map_err(|error| error.code)
    };
    assert_eq!(trusted(0o700, false).unwrap(), path.canonicalize().unwrap());
    for (mode, root_owned) in [
        // Not an executable, or one its group or anyone may write.
        (0o600, false),
        (0o720, false),
        (0o702, false),
        // Ours, or in a folder of ours, where only root's will do.
        (0o700, true),
    ] {
        assert_eq!(
            trusted(mode, root_owned).unwrap_err(),
            "trusted_browser_executable_required",
            "{mode:o}"
        );
    }
}
