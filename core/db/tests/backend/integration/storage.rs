use common::{bootstrapped, seeded, store};
use dispatch_core::testing as common;
use dispatch_core::{db, foundation::crypto, server::startup};
use serde_json::json;
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn core_storage_is_bound_to_its_dsp_on_every_open() {
    common::install(&[], &[]);
    let (_root, db, id) = bootstrapped();
    let core = db.dsp(&id).unwrap();
    let identity = core
        .all("SELECT dsp_id,provider,source FROM storage_identity", [])
        .unwrap();
    assert_eq!(
        identity,
        vec![json!({"dsp_id":id,"provider":"dispatch","source":"dispatch-v1"})]
    );
    core.exec(
        "UPDATE storage_identity SET dsp_id='dsp_00000000000000000000000000000000'",
        [],
    )
    .unwrap();
    drop(core);
    // Whose it is is asked of each connection as it opens.
    let reopened = db::Store::open(db.config.clone(), db.key.clone()).unwrap();
    assert_eq!(
        reopened.dsp(&id).err().unwrap().code,
        "dsp_storage_identity_mismatch"
    );
}

#[test]
fn an_open_core_database_is_refused_once_its_file_or_its_dsps_folder_is_not_as_it_was() {
    common::install(&[], &[]);
    let (_root, db, id) = bootstrapped();
    let refused = || db.dsp(&id).err().map(|error| error.code);
    assert_eq!(refused(), None);
    let file = db.area(&id, "data").unwrap().join("dispatch.sqlite");
    // Readable by others, or with a second name.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(refused().as_deref(), Some("unsafe_storage_file"));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(refused(), None);
    let hard = file.with_extension("hard");
    std::fs::hard_link(&file, &hard).unwrap();
    assert_eq!(refused().as_deref(), Some("unsafe_storage_file"));
    std::fs::remove_file(&hard).unwrap();
    assert_eq!(refused(), None);
    // Gone, or a link in its place.
    let away = file.with_extension("away");
    std::fs::rename(&file, &away).unwrap();
    assert_eq!(refused().as_deref(), Some("storage_file_missing"));
    symlink(&away, &file).unwrap();
    assert_eq!(refused().as_deref(), Some("unsafe_storage_file"));
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(&away, &file).unwrap();
    assert_eq!(refused(), None);
    // Its DSP's folder gone, as a deleted DSP's is.
    let folder = db.dsp_folder(&id).unwrap();
    let moved = folder.with_extension("moved");
    std::fs::rename(&folder, &moved).unwrap();
    assert_eq!(refused().as_deref(), Some("dsp_not_found"));
    std::fs::rename(&moved, &folder).unwrap();
    assert_eq!(refused(), None);
}

#[test]
fn a_change_under_way_is_seen_and_joined_however_many_databases_its_work_opens() {
    common::install(&[], &[]);
    let (_root, db, id) = bootstrapped();
    let others: Vec<String> = (0..16)
        .map(|n| {
            db.new_dsp(&format!("Other {n}"), "UTC", "test", false)
                .unwrap()
                .id
        })
        .collect();
    db.dsp(&id)
        .unwrap()
        .transaction(|| {
            db.dsp(&id)?.set("witness", &json!(1))?;
            for other in &others {
                db.dsp(other)?;
            }
            assert_eq!(db.dsp(&id)?.setting("witness", json!(0))?, 1);
            db.dsp(&id)?.set("witness", &json!(2))
        })
        .unwrap();
    assert_eq!(
        db.dsp(&id).unwrap().setting("witness", json!(0)).unwrap(),
        2
    );
}

#[test]
fn recorded_core_identity_is_not_recreated_when_missing() {
    common::install(&[], &[]);
    let (_root, db, id) = bootstrapped();
    let core = db.dsp(&id).unwrap();
    core.exec("DELETE FROM storage_identity", []).unwrap();
    drop(core);
    let config = db.config.clone();
    drop(db);
    assert_eq!(
        startup::prepare_storage(config).err().unwrap().code,
        "dsp_storage_identity_mismatch"
    );
}

#[test]
fn legacy_core_storage_is_adopted_once_without_losing_data() {
    common::install(&[], &[]);
    let (_root, db, id) = bootstrapped();
    let core = db.dsp(&id).unwrap();
    core.set("legacy.witness", &json!({"kept":true})).unwrap();
    core.0
        .execute_batch("DROP TABLE storage_identity; DELETE FROM schema_migrations WHERE id=5;")
        .unwrap();
    drop(core);
    let config = db.config.clone();
    drop(db);

    let reopened = startup::prepare_storage(config).unwrap();
    let core = reopened.dsp(&id).unwrap();
    assert_eq!(
        core.setting("legacy.witness", serde_json::Value::Null)
            .unwrap(),
        json!({"kept":true})
    );
    assert_eq!(
        core.all("SELECT dsp_id,provider,source FROM storage_identity", [])
            .unwrap(),
        vec![json!({"dsp_id":id,"provider":"dispatch","source":"dispatch-v1"})]
    );
    assert_eq!(
        core.0
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn startup_rejects_cross_dsp_core_database_substitution() {
    common::install(&[], &[]);
    let (_root, db) = seeded();
    let ids: Vec<String> = db
        .platform
        .all(
            "SELECT id FROM dsps WHERE name IN ('Northline Logistics','Summit Delivery') \
             ORDER BY name",
            [],
        )
        .unwrap()
        .into_iter()
        .map(|row| db::s(&row, "id").to_owned())
        .collect();
    let first = db.area(&ids[0], "data").unwrap().join("dispatch.sqlite");
    let second = db.area(&ids[1], "data").unwrap().join("dispatch.sqlite");
    let swap = db.config.root.join("core-swap.sqlite");
    let config = db.config.clone();
    drop(db);
    std::fs::rename(&first, &swap).unwrap();
    std::fs::rename(&second, &first).unwrap();
    std::fs::rename(&swap, &second).unwrap();

    assert_eq!(
        startup::prepare_storage(config).err().unwrap().code,
        "dsp_storage_identity_mismatch"
    );
}

#[test]
fn startup_removes_owned_browseros_runs_and_rejects_unknown_entries() {
    common::install(&[], &[]);
    let (_root, db) = store();
    let runs = db::private_dir(&db.config.environment_root().join("browser-runs")).unwrap();
    for prefix in ["run", "browseros"] {
        db::private_dir(&runs.join(crypto::id(prefix).unwrap())).unwrap();
    }
    startup::clean_browser_runs(&db.config).unwrap();
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0);
    let unknown = runs.join("unrecognized");
    db::private_dir(&unknown).unwrap();
    assert_eq!(
        startup::clean_browser_runs(&db.config).unwrap_err().code,
        "unexpected_browser_run"
    );
    assert!(unknown.exists());
}

#[test]
fn private_storage_rejects_links_and_world_readable_files() {
    common::install(&[], &[]);
    let (root, db) = store();
    let first = root.path().join("private");
    db::write_private(&first, b"private").unwrap();
    let link = root.path().join("link");
    symlink(&first, &link).unwrap();
    assert!(db::private_file(&link, false).is_err());
    let hard = root.path().join("hard");
    std::fs::hard_link(&first, &hard).unwrap();
    assert!(db::private_file(&first, false).is_err());
    std::fs::remove_file(hard).unwrap();
    std::fs::set_permissions(&first, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(db::private_file(&first, false).is_err());
    assert!(db.area("../escape", "data").is_err());
}

#[test]
fn legacy_account_database_is_rejected_without_changing_its_schema() {
    common::install(&[], &[]);
    let (_root, db) = store();
    let config = db.config.clone();
    db.platform
        .0
        .pragma_update(None, "user_version", 2)
        .unwrap();
    drop(db);
    let error = startup::prepare_storage(config.clone()).err().unwrap();
    assert_eq!(error.code, "incompatible_database");
    let old = rusqlite::Connection::open(config.platform().join("accounts.sqlite")).unwrap();
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn essential_background_failure_stops_readiness_and_normal_shutdown_is_clean() {
    use dispatch_core::{Error, supervise};
    let (stop, receiver) = tokio::sync::watch::channel(false);
    assert!(
        supervise(async { Err(Error::new("scheduler_failed", 500)) }, stop)
            .await
            .is_err()
    );
    assert!(*receiver.borrow());
    let (stop, receiver) = tokio::sync::watch::channel(false);
    assert!(
        supervise(async { panic!("fixture panic") }, stop)
            .await
            .is_err()
    );
    assert!(*receiver.borrow());
    let (stop, _) = tokio::sync::watch::channel(true);
    assert!(supervise(async { Ok(()) }, stop).await.is_ok());
}
