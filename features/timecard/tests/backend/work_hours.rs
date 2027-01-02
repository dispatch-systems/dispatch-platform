use super::*;
use crate::{TimecardStore, testing};
use dispatch_paycom::{PaycomStore, fixtures};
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
    let live = {
        testing::ready_connection(&db, &dsp, dispatch_paycom::PROVIDER)?;
        db.enqueue_timecards(&dsp, None, "hours-live")?;
        let job = db.claim_job("worker", |_, _| true)?.unwrap();
        let employee = &current["employees"][0];
        db.start_live(
            &job.id,
            "worker",
            &json!({
                "from":current["from"],"to":current["to"],"roster":[employee],
                "collectedAt":"2026-09-20T16:10:00Z"
            }),
        )?;
        db.stage_paycom(&job.id, "worker", employee, &[json!({
            "employeeCode":"E001","date":"2026-09-20","hours":0,
            "status":"Missing punch","punches":[{"in":"09:02","inKind":"IN DAY","out":null,"outKind":null,"hours":null}]
        })])?;
        let staged = driver(fetch()?);
        assert_eq!(staged.clock_in, Some(542));
        assert_eq!(staged.deadline, Some(18 * 60 + 2));
        job
    };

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

    // A job that started at 11:50 PM Saturday cannot certify a zero for Saturday.
    let employee = &current["employees"][0];
    db.start_live(
        &live.id,
        "worker",
        &json!({
            "from":previous["from"],"to":previous["to"],"roster":[employee],
            "collectedAt":"2026-09-20T06:50:00Z"
        }),
    )?;
    db.stage_paycom(
        &live.id,
        "worker",
        employee,
        &[json!({
            "employeeCode":"E001","date":"2026-09-19","hours":0,
            "status":"No punches","punches":[]
        })],
    )?;
    let partial = driver(fetch()?);
    assert_eq!(partial.issue, Some(WorkIssue::Incomplete));
    assert_eq!(partial.deadline, None);
    Ok(())
}

#[test]
fn only_confirmed_leave_clears_review_and_a_correction_replaces_its_pay_codes() -> Result<()> {
    testing::install(
        &[&dispatch_cortex::COLLECTOR, &dispatch_paycom::COLLECTOR],
        &[&crate::FEATURE],
    );
    let (_root, db, dsp) = testing::bootstrapped();
    let today = clock::date("2026-09-19")?;
    let zone = clock::zone("America/Los_Angeles")?;
    let scope = dispatch_paycom::timecards::EmployeeSync {
        employee_code: "E001".into(),
        from: "2026-09-06".into(),
        to: "2026-09-19".into(),
    };
    let mut period = scope.fixture("UTC")?;
    period["collectedAt"] = json!("2026-09-19T18:00:00Z");
    let leave = "[PWR] Paid Time Off Weighted";
    let bonus = "[LK2] Amazon Look Back Bonus";
    let cards = &mut period["timecards"];
    cards[7] = json!({
        "employeeCode":"E001","date":"2026-09-13","hours":8,"status":"No punches","punches":[],
        "payRows":[{"payCode":leave,"hours":null,"totalHours":8}]
    });
    cards[8] = json!({
        "employeeCode":"E001","date":"2026-09-14","hours":8.35,"status":"No punches","punches":[],
        "payRows":[{"payCode":leave,"hours":null,"totalHours":null},
                   {"payCode":bonus,"hours":0,"totalHours":8.35}]
    });
    // Actual punches still count even with a leave code.
    cards[9]["payRows"] = json!([{"payCode":leave,"hours":null,"totalHours":8.5}]);
    cards[13]["status"] = json!("Missing punch");
    cards[13]["punches"] = json!([{"in":"09:00","inKind":"IN DAY","out":null,"hours":null}]);
    let fetch = || -> Result<WorkDriver> {
        let hours = read(&db, &dsp, &Everyone::default(), today, &zone, false)?;
        Ok(hours
            .drivers
            .into_iter()
            .find(|row| row.id == "employee:E001")
            .unwrap())
    };
    db.publish_timecards(&dsp, &period)?;
    let row = fetch()?;
    assert_eq!(row.issue, None);
    assert_eq!(
        row.days,
        [
            Some(0),
            Some(0),
            Some(510),
            Some(510),
            Some(510),
            Some(510),
            Some(0)
        ]
    );
    assert_eq!(row.deadline, Some(35 * 60));

    // A code-only change must publish even when hours and punches haven't changed.
    let mut correction = period.clone();
    correction["collectedAt"] = json!("2026-09-19T18:01:00Z");
    correction["timecards"][7]["payRows"][0]["payCode"] = json!("[PWR] Other pay");
    db.publish_timecards(&dsp, &correction)?;
    let row = fetch()?;
    assert_eq!(row.issue, Some(WorkIssue::Punch));
    assert_eq!(row.deadline, None);

    period["collectedAt"] = json!("2026-09-19T18:02:00Z");
    crate::backend::punches::sync::publish_employee_timecard(&db, &dsp, &scope, &period)?;
    assert_eq!(fetch()?.deadline, Some(35 * 60));

    // A new live card must stand on its own, even over a previously confirmed day.
    testing::ready_connection(&db, &dsp, dispatch_paycom::PROVIDER)?;
    db.enqueue_timecards(&dsp, None, "leave-live")?;
    let job = db.claim_job("worker", |_, _| true)?.unwrap();
    db.start_live(
        &job.id,
        "worker",
        &json!({
            "from":period["from"],"to":period["to"],"roster":period["employees"],
            "collectedAt":"2026-09-19T18:03:00Z"
        }),
    )?;
    let staged = |card| -> Result<WorkDriver> {
        db.stage_paycom(&job.id, "worker", &period["employees"][0], &[card])?;
        fetch()
    };
    let card = &period["timecards"][8];
    let mut legacy = card.clone();
    legacy.as_object_mut().unwrap().remove("payRows");
    let mut mixed = card.clone();
    mixed["payRows"][1]["payCode"] = json!("REG");
    let mut paid_bonus = card.clone();
    paid_bonus["payRows"][1]["hours"] = json!(1);
    let mut mismatch = card.clone();
    mismatch["payRows"][1]["totalHours"] = json!(7);
    let mut missing = card.clone();
    missing["status"] = json!("Missing punch");
    for uncertain in [legacy, mixed, paid_bonus, mismatch, missing] {
        let row = staged(uncertain)?;
        assert_eq!(row.issue, Some(WorkIssue::Punch));
        assert_eq!(row.deadline, None);
    }
    assert_eq!(staged(card.clone())?.deadline, Some(35 * 60));
    Ok(())
}

#[test]
fn overnight_minutes_are_split_at_both_window_edges_and_exclude_meals() -> Result<()> {
    testing::install(
        &[&dispatch_cortex::COLLECTOR, &dispatch_paycom::COLLECTOR],
        &[&crate::FEATURE],
    );
    let (_root, db, dsp) = testing::bootstrapped();
    let today = clock::date("2026-09-20")?;
    let zone = clock::zone("America/Los_Angeles")?;
    let mut previous = fixtures::fixture_date("UTC", Some(today - 1.day()))?;
    previous["collectedAt"] = json!("2026-09-20T10:00:00Z");
    for card in previous["timecards"].as_array_mut().unwrap() {
        if card["employeeCode"] != "E001" {
            continue;
        }
        if card["date"] == "2026-09-13" {
            card["punches"] = json!([
                {"in":"22:00","inKind":"IN DAY","out":"02:00","outKind":"OUT DAY","hours":null}
            ]);
        } else if card["date"] == "2026-09-19" {
            card["punches"] = json!([
                {"in":"22:00","inKind":"IN DAY","out":"00:30","outKind":"OUT LUNCH","hours":null},
                {"in":"01:00","inKind":"IN LUNCH","out":"02:00","outKind":"OUT DAY","hours":null}
            ]);
        }
    }
    db.publish_timecards(&dsp, &previous)?;
    let mut current = fixtures::fixture_date("UTC", Some(today))?;
    current["collectedAt"] = json!("2026-09-20T21:00:00Z");
    let card = &mut current["timecards"][0];
    card["status"] = json!("Missing punch");
    card["punches"] =
        json!([{"in":"09:00","inKind":"IN DAY","out":null,"outKind":null,"hours":null}]);
    db.publish_timecards(&dsp, &current)?;
    let hours = read(&db, &dsp, &Everyone::default(), today, &zone, false)?;
    let row = hours
        .drivers
        .iter()
        .find(|row| row.id == "employee:E001")
        .unwrap();
    assert_eq!(row.issue, None);
    assert_eq!(
        row.days,
        [
            Some(630),
            Some(510),
            Some(510),
            Some(510),
            Some(510),
            Some(120),
            Some(90)
        ]
    );
    assert_eq!(row.deadline, Some(21 * 60));
    Ok(())
}

#[test]
fn station_clock_changes_cover_late_plans_and_following_days() -> Result<()> {
    let zone = clock::zone("America/Los_Angeles")?;
    assert_eq!(
        clock_changes(clock::date("2026-11-01")?, &zone),
        [(120, 60)]
    );
    assert_eq!(
        clock_changes(clock::date("2026-03-07")?, &zone),
        [(1560, 1620)]
    );
    assert!(clock_changes(clock::date("2026-03-09")?, &zone).is_empty());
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
