use super::*;

#[test]
fn daily_keeps_every_shift_and_collects_each_run_of_equal_days_once() {
    let worked = [("a", ""), ("b", ""), ("a", " "), ("a", "")]
        .map(|(id, day)| (id.to_owned(), day.to_owned()));
    let days = Workdays::daily(worked.to_vec());
    assert_eq!(days.worked, worked);
    assert_eq!(days.collected, ["", " ", ""]);
}

#[test]
fn worked_uses_the_last_column_of_each_name_and_trims_only_ids() {
    let db = Db(rusqlite::Connection::open_in_memory().unwrap());
    let rows = worked(
        &db,
        "SELECT 'old' day,'old' id,' 2026-09-01 ' day,\
         char(12288)||'A'||CAST(x'ff' AS TEXT)||' ' id \
         UNION ALL SELECT 'old','old',NULL,x'41' \
         UNION ALL SELECT 'old','old',1,2.5",
    )
    .unwrap();
    assert_eq!(
        rows,
        [
            ("A\u{fffd}".to_owned(), " 2026-09-01 ".to_owned()),
            (String::new(), String::new()),
            (String::new(), String::new()),
        ]
    );
    let error = worked(&db, "SELECT 1 id,2 date WHERE 0").unwrap_err();
    assert_eq!(error.code, "people_columns");
}
