use super::*;
use crate::backend::TimecardStore;
use dispatch_core::{
    foundation::config::{Config, Environment},
    server::{operations, startup},
};
use dispatch_paycom::fixtures;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_scoped_publication_rejects_other_employees_periods_and_incomplete_captures() -> Result<()> {
    crate::testing::install(
        &[&dispatch_paycom::COLLECTOR, &dispatch_cortex::COLLECTOR],
        &[&crate::FEATURE],
    );
    let root = tempfile::tempdir()?;
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700))?;
    let mut config = Config::load()?;
    config.root = root.path().into();
    config.development = true;
    config.fixture = true;
    config.environment = Environment::Preview;
    let store = startup::prepare_storage(config)?;
    let bootstrap = operations::bootstrap(
        &store,
        "sync@example.test",
        "Sync",
        "Owner",
        "test-password-long",
    )?;
    let id = s(&bootstrap["dsp"], "id");
    let full = fixtures::fixture_date("UTC", Some("2026-08-22".parse().unwrap()))?;
    store.publish_timecards(id, &full)?;
    let scope = EmployeeSync {
        employee_code: "E001".into(),
        from: "2026-08-09".into(),
        to: "2026-08-22".into(),
    };
    let mut capture = scope.fixture("UTC")?;
    capture["collectedAt"] = json!("2099-01-02T00:00:00Z");
    capture["sources"] = json!([{"employeeCode":"E001","periodKey":"P1",
        "url":"https://paycom.example/timecard/accepted"}]);
    publish_employee_timecard(&store, id, &scope, &capture)?;
    let saved = store.employee_timecard(id, "E001", Some(&scope.period()))?;
    assert_eq!(saved.timecards.len(), 14);
    let mut wrong = capture.clone();
    wrong["employees"] = full["employees"].clone();
    assert!(publish_employee_timecard(&store, id, &scope, &wrong).is_err());
    let mut wrong = capture.clone();
    wrong["from"] = json!("2026-08-08");
    assert!(publish_employee_timecard(&store, id, &scope, &wrong).is_err());
    let mut wrong = capture.clone();
    wrong["timecards"].as_array_mut().unwrap().pop();
    assert!(publish_employee_timecard(&store, id, &scope, &wrong).is_err());
    let other = EmployeeSync {
        employee_code: "E002".into(),
        ..scope.clone()
    };
    assert!(publish_employee_timecard(&store, id, &other, &capture).is_err());
    assert_eq!(
        store.employee_timecard(id, "E001", Some(&scope.period()))?,
        saved
    );
    assert_eq!(
        super::super::employees::roster(&store, id)?
            .page("", 0, None, false, None)
            .total,
        12
    );
    let db = store.collector(id, paycom::PROVIDER)?;
    for expected in capture["timecards"].as_array().unwrap() {
        let actual = saved
            .timecards
            .iter()
            .find(|card| card.card.date == expected["date"])
            .unwrap();
        let punches: Vec<crate::Punch> = serde_json::from_value(expected["punches"].clone())?;
        assert_eq!(actual.card.punches, punches);
    }
    let mut stale = capture.clone();
    stale["collectedAt"] = json!("2099-01-01T00:00:00Z");
    stale["timecards"][13]["punches"][0]["in"] = json!("07:55");
    stale["sources"][0]["url"] = json!("https://paycom.example/timecard/stale");
    publish_employee_timecard(&store, id, &scope, &stale)?;
    assert_eq!(
        store.employee_timecard(id, "E001", Some(&scope.period()))?,
        saved
    );

    // Equal timestamps still replace; a later capture is stored whole.
    capture["timecards"][13]["punches"][0]["in"] = json!("07:56");
    publish_employee_timecard(&store, id, &scope, &capture)?;
    capture["collectedAt"] = json!("2099-01-03T00:00:00Z");
    publish_employee_timecard(&store, id, &scope, &capture)?;
    assert_eq!(
        db.one("SELECT data FROM employee_timecard_syncs", [])?
            .unwrap()["data"],
        capture.to_string()
    );
    let current = store.employee_timecard(id, "E001", Some(&scope.period()))?;
    assert_eq!(
        current.timecards[0].card.punches[0].clock_in.as_deref(),
        Some("07:56")
    );
    assert_eq!(
        current.timecards[0].card.source_url.as_deref(),
        Some("https://paycom.example/timecard/accepted")
    );
    let selected = ["E001".to_owned()];
    let range =
        store.daily_timecards_range(id, &scope.from, &scope.to, "name", false, Some(&selected))?;
    assert_eq!(
        range[&scope.to].rows[0].card.punches[0].clock_in.as_deref(),
        Some("07:56")
    );
    assert_eq!(
        range[&scope.to].rows[0].card.source_url.as_deref(),
        Some("https://paycom.example/timecard/accepted")
    );

    // A publication that fails leaves the capture it would have replaced.
    let before_rows = db.all("SELECT * FROM employee_timecard_syncs", [])?;
    db.0.execute_batch(
        "CREATE TRIGGER reject_sync_write AFTER UPDATE ON employee_timecard_syncs
         BEGIN SELECT RAISE(ABORT,'fixture_sync_failure'); END;",
    )?;
    capture["collectedAt"] = json!("2099-01-08T00:00:00Z");
    capture["timecards"][13]["punches"][0]["in"] = json!("07:54");
    assert!(publish_employee_timecard(&store, id, &scope, &capture).is_err());
    assert_eq!(
        db.all("SELECT * FROM employee_timecard_syncs", [])?,
        before_rows
    );
    db.0.execute_batch("DROP TRIGGER reject_sync_write;")?;
    db.exec("DELETE FROM employee_timecard_syncs", [])?;
    assert_eq!(
        store
            .employee_timecard(id, "E001", Some(&scope.period()))?
            .employee
            .name,
        "Avery Morgan"
    );
    assert!(
        EmployeeSync::parse(
            &json!({"employeeCode":"E001","from":scope.from,"to":scope.to,"date":scope.from})
        )
        .is_err()
    );
    Ok(())
}
