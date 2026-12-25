use super::*;
use crate::backend::{RoutesStore, staging::stage_capture, tests::request};
use dispatch_core::State;
use dispatch_cortex::routes::{Mode, fixture};

#[tokio::test]
async fn sharing_a_days_drivers_skips_identical_rows_but_keeps_changes_and_seen_day_bounds() {
    crate::testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, store, dsp) = crate::testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let asked = request(Mode::Final);
    let capture = fixture(&asked).unwrap();
    let staged = stage_capture(&state, &dsp, "shared-merge", asked, capture, |_| Ok(()))
        .await
        .unwrap();
    let db = store.routes_db(&dsp).unwrap();
    let share_on = |day: &str| {
        db.transaction(|| share(&db, &staged.publication, day))
            .unwrap()
    };
    share_on(&staged.day);
    db.0.execute_batch(
        "CREATE TEMP TABLE rewritten(id TEXT NOT NULL);
         CREATE TEMP TRIGGER rewritten_driver AFTER UPDATE ON drivers
         BEGIN INSERT INTO rewritten VALUES (new.transporter_id); END;",
    )
    .unwrap();
    let stage_again = || {
        let columns = DRIVER_COLUMNS.join(",");
        db.exec(
            &format!(
                "INSERT INTO staged_drivers(publication_id,transporter_id,{columns}) \
                 SELECT ?1,transporter_id,{columns} FROM drivers"
            ),
            [&staged.publication],
        )
        .unwrap()
    };
    let rewritten = || db.count("SELECT count(*) FROM rewritten", []).unwrap();

    // Sent again as they are, on a day they were seen, none is written.
    assert_eq!(stage_again(), 2);
    share_on(&staged.day);
    assert_eq!(rewritten(), 0);

    // One sent changed is written, and an earlier day widens the days both were seen.
    stage_again();
    let changed = "UPDATE staged_drivers SET initials='CH' WHERE transporter_id='driver-1'";
    db.exec(changed, []).unwrap();
    share_on("2026-09-24");
    assert_eq!(rewritten(), 2);
    let drivers =
        "SELECT initials,first_seen_day,last_seen_day FROM drivers ORDER BY transporter_id";
    let seen = |initials: &str| json!({"initials":initials,"first_seen_day":"2026-09-24","last_seen_day":staged.day});
    assert_eq!(db.all(drivers, []).unwrap(), [seen("CH"), seen("FD")]);
    assert_eq!(
        db.count("SELECT count(*) FROM staged_drivers", []).unwrap(),
        0
    );
}
