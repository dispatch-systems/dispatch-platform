use super::LATEST;
use dispatch_core::db::Db;
use std::os::unix::fs::PermissionsExt;

fn private() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    root
}

#[test]
fn employee_history_uses_the_code_index() {
    crate::testing::install(
        &[&dispatch_paycom::COLLECTOR, &dispatch_cortex::COLLECTOR],
        &[&crate::FEATURE],
    );
    let root = private();
    let file = root.path().join("paycom.sqlite");
    let db = Db::create(&file, dispatch_paycom::DATABASE, "").unwrap();
    let plan = db
        .all(&format!("EXPLAIN QUERY PLAN {LATEST}"), ["E001"])
        .unwrap();
    assert!(
        plan.iter().any(|row| row["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("employees_by_code")),
        "{plan:?}"
    );
    assert!(
        !plan.iter().any(|row| row["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("SCAN e")),
        "{plan:?}"
    );
}

#[test]
fn todays_roster_is_the_current_one_only_on_the_day_it_was_collected() {
    use crate::backend::TimecardStore;
    use serde_json::json;
    crate::testing::install(
        &[&dispatch_paycom::COLLECTOR, &dispatch_cortex::COLLECTOR],
        &[&crate::FEATURE],
    );
    let (_root, store, dsp) = dispatch_core::testing::bootstrapped();
    let person = |code: &str, active: bool| {
        json!({"code":code,"name":code,"department":"Delivery",
            "position":"Driver","station":"","active":active})
    };
    let mut roster = json!({"from":"2026-09-06","to":"2026-09-19","timecards":[],
        "employees":[person("E1", true), person("E2", false)],
        "collectedAt":"2026-09-07T12:00:00Z"});
    assert_eq!(
        super::roster_of_today(&store, &dsp).unwrap(),
        [] as [serde_json::Value; 0]
    );
    store.publish_timecards(&dsp, &roster).unwrap();
    assert_eq!(
        super::roster_of_today(&store, &dsp).unwrap(),
        [] as [serde_json::Value; 0]
    );
    roster["collectedAt"] = json!(dispatch_core::db::iso());
    store.publish_timecards(&dsp, &roster).unwrap();
    assert_eq!(
        super::roster_of_today(&store, &dsp).unwrap(),
        [json!({"code":"E1","position":"Driver"})]
    );
}
