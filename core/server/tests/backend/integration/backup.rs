//! What a backup leaves out, and which ones `restore` takes, by whether each DSP's database is
//! marked as holding its people.
use dispatch_core::{
    db::{HOUSE_NUMBERS, Store, private_dir, write_private},
    server::operations::{backup, restore},
    testing::{bootstrapped, install},
};
use serde_json::Value;
use std::{fs, path::Path};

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
fn a_backup_that_does_not_list_an_active_dsps_database_is_refused_with_nothing_written() {
    install(&[], &[]);
    let (_root, db, dsp) = bootstrapped();
    let external = tempfile::tempdir().unwrap();
    let (kept, restored) = (external.path().join("kept"), external.path().join("copy"));
    backup(&db.config, &kept).unwrap();
    // The database itself stays beside the list, marked, and unchecked.
    let list = kept.join("backup.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    let database = format!("dsps/{dsp}/data/dispatch.sqlite");
    let files = manifest["files"].as_array_mut().unwrap();
    files.retain(|file| file["path"] != database.as_str());
    fs::write(&list, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert!(kept.join(&database).is_file());
    assert_eq!(
        restore(&kept, &restored).unwrap_err().code,
        "invalid_backup"
    );
    assert!(!restored.exists());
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

#[test]
fn a_backup_leaves_out_the_maps_public_house_numbers_and_keeps_its_private_additions() {
    install(&[], &[]);
    let (_root, db, _dsp) = bootstrapped();
    let numbers = db.config.environment_root().join(HOUSE_NUMBERS);
    let additions = db.config.environment_root().join("route-maps/shared");
    for folder in [&numbers, &additions] {
        private_dir(folder).unwrap();
        write_private(&folder.join("map"), b"map").unwrap();
    }
    let external = tempfile::tempdir().unwrap();
    let (kept, restored) = (external.path().join("kept"), external.path().join("copy"));
    backup(&db.config, &kept).unwrap();
    restore(&kept, &restored).unwrap();
    for copy in [&kept, &restored] {
        let holds = |folder: &Path| {
            copy.join(folder.strip_prefix(&db.config.root).unwrap())
                .exists()
        };
        assert!(!holds(&numbers));
        assert!(holds(&additions.join("map")));
    }
}
