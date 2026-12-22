use super::*;
use crate::backend::{RoutesStore, staging::stage_capture, tests::request};
use dispatch_core::State;
use dispatch_cortex::routes::{Mode, fixture};

#[tokio::test]
async fn publication_merges_skip_identical_shared_rows_but_keep_changes_and_seen_day_bounds() {
    crate::testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, store, dsp) = crate::testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let asked = request(Mode::Final);
    let capture = fixture(&asked).unwrap();
    let staged = stage_capture(&state, &dsp, "shared-merge", asked, capture, |_| Ok(()))
        .await
        .unwrap();
    let db = store.routes_db(&dsp).unwrap();
    // The addresses, new to the DSP, were shared as the day was staged.
    assert!(db.count("SELECT count(*) FROM addresses", []).unwrap() > 0);
    db.transaction(|| share(&db, &staged.publication, &staged.day))
        .unwrap();
    assert!(db.count("SELECT count(*) FROM drivers", []).unwrap() > 0);
    db.0.execute_batch(
        "CREATE TEMP TABLE rewritten(table_name TEXT NOT NULL);
         CREATE TEMP TRIGGER rewritten_address AFTER UPDATE ON addresses
         BEGIN INSERT INTO rewritten VALUES ('addresses'); END;
         CREATE TEMP TRIGGER rewritten_driver AFTER UPDATE ON drivers
         BEGIN INSERT INTO rewritten VALUES ('drivers'); END;",
    )
    .unwrap();
    let stage_again = || {
        for (table, key, columns) in [
            ("addresses", "address_id", ADDRESS_COLUMNS),
            ("drivers", "transporter_id", DRIVER_COLUMNS),
        ] {
            let columns = std::iter::once(key)
                .chain(columns.iter().copied())
                .collect::<Vec<_>>()
                .join(",");
            db.exec(&format!(
                "INSERT INTO staged_{table}(publication_id,{columns}) SELECT ?1,{columns} FROM {table}"
            ), [&staged.publication]).unwrap();
        }
    };
    stage_again();
    db.transaction(|| share(&db, &staged.publication, &staged.day))
        .unwrap();
    assert_eq!(db.count("SELECT count(*) FROM rewritten", []).unwrap(), 0);
    stage_again();
    let city = || {
        let address = db.one("SELECT city FROM addresses LIMIT 1", []);
        s(&address.unwrap().unwrap(), "city").to_owned()
    };
    let before = city();
    db.exec("UPDATE staged_addresses SET city='Changed city'", [])
        .unwrap();
    // One a page would show differently waits for its day to be published.
    let ahead = || share_ahead(&db, &staged.publication, &staged.day, "").unwrap();
    assert!(ahead().is_some());
    assert_eq!(city(), before);
    // One shared ahead is written again if another day was published over it meanwhile.
    db.exec("UPDATE addresses SET city='Changed city'", [])
        .unwrap();
    ahead();
    db.exec("UPDATE addresses SET city='Another day''s'", [])
        .unwrap();
    db.exec("DELETE FROM rewritten", []).unwrap();
    db.transaction(|| share(&db, &staged.publication, "2026-09-24"))
        .unwrap();
    let rewritten = "SELECT count(*) FROM rewritten WHERE table_name='addresses'";
    assert!(db.count(rewritten, []).unwrap() > 0);
    let address = db
        .one(
            "SELECT city,first_seen_day,last_seen_day FROM addresses LIMIT 1",
            [],
        )
        .unwrap()
        .unwrap();
    assert_eq!(s(&address, "city"), "Changed city");
    assert_eq!(s(&address, "first_seen_day"), "2026-09-24");
    assert_eq!(s(&address, "last_seen_day"), staged.day);
    let driver = db
        .one(
            "SELECT first_seen_day,last_seen_day FROM drivers LIMIT 1",
            [],
        )
        .unwrap()
        .unwrap();
    assert_eq!(s(&driver, "first_seen_day"), "2026-09-24");
    assert_eq!(s(&driver, "last_seen_day"), staged.day);
}
