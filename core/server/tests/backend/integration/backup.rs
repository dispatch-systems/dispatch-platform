//! Which backups `restore` takes, by whether each DSP's database is marked as holding its people.
use dispatch_core::{
    db::Store,
    server::operations::{backup, restore},
    testing::{bootstrapped, install},
};

/// Leaves the DSP's database as one before v0.0.29 was, unmarked as holding its people.
fn unmark(db: &Store, dsp: &str) {
    let marked = db
        .dsp(dsp)
        .unwrap()
        .exec("DELETE FROM settings WHERE key='accounts.directory'", [])
        .unwrap();
    assert_eq!(marked, 1);
}

#[test]
fn a_backup_from_before_dsps_held_their_people_is_refused_with_nothing_written() {
    install(&[], &[]);
    let (_root, db, dsp) = bootstrapped();
    unmark(&db, &dsp);
    let external = tempfile::tempdir().unwrap();
    let restored = external.path().join("copy");
    for status in ["active", "suspended"] {
        db.platform
            .exec("UPDATE dsps SET status=? WHERE id=?", [status, &dsp])
            .unwrap();
        let kept = external.path().join(status);
        backup(&db.config, &kept).unwrap();
        assert_eq!(
            restore(&kept, &restored).unwrap_err().code,
            "backup_older_than_v0_0_29"
        );
        assert!(!restored.exists());
    }
}

#[test]
fn a_backup_holding_a_dsp_whose_setup_failed_is_restored() {
    install(&[], &[]);
    let (_root, db, dsp) = bootstrapped();
    let failed = db
        .new_dsp("Failed Logistics", "UTC", "system", false)
        .unwrap()
        .id;
    unmark(&db, &failed);
    db.platform
        .exec("UPDATE dsps SET status='failed' WHERE id=?", [&failed])
        .unwrap();
    let external = tempfile::tempdir().unwrap();
    let (kept, restored) = (external.path().join("kept"), external.path().join("copy"));
    backup(&db.config, &kept).unwrap();
    restore(&kept, &restored).unwrap();
    for id in [&dsp, &failed] {
        let database = restored.join("dsps").join(id).join("data/dispatch.sqlite");
        assert!(database.is_file());
    }
}
