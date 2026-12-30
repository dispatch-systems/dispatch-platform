use super::*;
use crate::{TimecardStore, testing};
use dispatch_paycom::fixtures;
use serde_json::json;

#[test]
fn one_window_joins_periods_but_an_early_read_or_an_open_past_shift_cannot_grant_hours()
-> Result<()> {
    testing::install(
        &[&dispatch_cortex::COLLECTOR, &dispatch_paycom::COLLECTOR],
        &[&crate::FEATURE],
    );
    let (_root, db, dsp) = testing::bootstrapped();
    let today = clock::date("2026-09-20")?;
    let zone = clock::zone("America/Los_Angeles")?;
    let mut previous = fixtures::fixture_date("UTC", Some(today - 1.day()))?;
    previous["collectedAt"] = json!("2026-09-20T05:00:00Z"); // still Saturday at the station
    db.publish_timecards(&dsp, &previous)?;
    let mut current = fixtures::fixture_date("UTC", Some(today))?;
    current["collectedAt"] = json!("2026-09-20T21:00:00Z");
    let card = &mut current["timecards"][0];
    card["punches"] = json!([
        {"in":"09:17","inKind":"IN DAY","out":"12:00","outKind":"OUT LUNCH","hours":null},
        {"in":"12:30","inKind":"IN LUNCH","out":null,"outKind":null,"hours":null}
    ]);
    card["status"] = json!("Missing punch");
    db.publish_timecards(&dsp, &current)?;
    let fetch = || read(&db, &dsp, &Everyone::default(), today, &zone, false);
    let driver = |hours: WorkHours| {
        hours
            .drivers
            .into_iter()
            .find(|d| d.id == "employee:E001")
            .unwrap()
    };
    let pending = driver(fetch()?);
    assert_eq!(pending.issue, Some(WorkIssue::Incomplete));
    assert_eq!(pending.clock_in, Some(557));
    assert_eq!(pending.deadline, None);

    previous["collectedAt"] = json!("2026-09-20T08:00:00Z");
    db.publish_timecards(&dsp, &previous)?;
    let open = driver(fetch()?);
    assert_eq!(open.issue, None);
    assert_eq!(
        open.days,
        [
            Some(510),
            Some(510),
            Some(510),
            Some(510),
            Some(510),
            Some(510),
            Some(163)
        ]
    );
    // 51 hours across the prior six days, with 9 available and 30 minutes off clock.
    assert_eq!(open.deadline, Some(18 * 60 + 47));
    assert!(open.running_since.is_some());

    // The first live IN DAY must take over before the whole collection publishes.
    {
        use dispatch_paycom::PaycomStore;
        testing::ready_connection(&db, &dsp, dispatch_paycom::PROVIDER)?;
        db.enqueue_timecards(&dsp, None, "hours-live")?;
        let job = db.claim_job("worker", |_, _| true)?.unwrap();
        let employee = &current["employees"][0];
        db.start_live(
            &job.id,
            "worker",
            &json!({
                "from":current["from"],"to":current["to"],"roster":[employee]
            }),
        )?;
        db.stage_paycom(&job.id, "worker", employee, &[json!({
            "employeeCode":"E001","date":"2026-09-20","hours":0,
            "status":"Missing punch","punches":[{"in":"09:02","inKind":"IN DAY","out":null,"outKind":null,"hours":null}]
        })])?;
        let staged = driver(fetch()?);
        assert_eq!(staged.clock_in, Some(542));
        assert_eq!(staged.deadline, Some(18 * 60 + 2));
    }

    let last = previous["timecards"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|card| card["employeeCode"] == "E001" && card["date"] == "2026-09-19")
        .unwrap();
    last["punches"] = json!([{"in":"09:00","inKind":"IN DAY","out":null,"hours":null}]);
    last["status"] = json!("Missing punch");
    previous["collectedAt"] = json!("2026-09-20T09:00:00Z");
    db.publish_timecards(&dsp, &previous)?;
    let missing = driver(fetch()?);
    assert_eq!(missing.issue, Some(WorkIssue::Punch));
    assert_eq!(missing.deadline, None);
    Ok(())
}

#[test]
fn a_backup_and_two_published_shifts_have_one_window_without_name_matching() {
    let shift = |id: &str, kind, published, start| Shift {
        driver_id: id.into(),
        driver_name: Some("Lee".into()),
        shift_name: "Delivery".into(),
        kind,
        published,
        start_minute: start,
        end_minute: start + 180,
    };
    let mut drivers = BTreeMap::new();
    add_shifts(
        &mut drivers,
        &Everyone::default(),
        dispatch_cortex::SOURCE,
        &[
            shift("one", Kind::Backup, true, 420),
            shift("one", Kind::Working, true, 540),
            shift("one", Kind::Working, true, 810),
            shift("one", Kind::Working, false, 1020),
            shift("two", Kind::Off, true, 0),
            shift("three", Kind::Working, false, 480),
        ],
    );
    assert_eq!(drivers.len(), 2);
    let one = &drivers["shift:one"].row;
    assert_eq!(one.assignment, Some(WorkAssignment::Working));
    assert_eq!((one.shift_start, one.shift_end), (Some(540), Some(990)));
    assert_eq!(
        drivers["shift:two"].row.assignment,
        Some(WorkAssignment::Off)
    );
}
