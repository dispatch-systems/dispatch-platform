//! What Schedules exposes, as a feature using it finds it: only while it's on for the
//! DSP.
use crate::{
    ShiftsStore,
    backend::support::{station, week_on},
};
use dispatch_core::testing;
use dispatch_shifts_contract::{Kind, Shift};

#[test]
fn scheduled_shifts_reads_a_day_as_its_newest_read_listed_it_only_while_shifts_is_on() {
    testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, db, dsp) = testing::bootstrapped();
    station(&db, &dsp);
    let offered = dispatch_shifts_contract::for_dsp(&db, &dsp)
        .unwrap()
        .expect("Schedules is on");
    assert!(offered.source() == dispatch_cortex::SOURCE);
    // A day no read holds is unknown, not empty.
    assert_eq!(offered.day(&db, &dsp, "2026-11-22").unwrap(), None);
    assert_eq!(
        offered.day(&db, &dsp, "11/22/2026").unwrap_err().code,
        "invalid_date"
    );
    // Saturday's read holds the Sunday after: who works it, the earliest start first, and a
    // shift no longer listed or no longer active left out.
    let mut read = week_on(&db, &dsp, "2026-11-21", 1_790_830_800_000);
    db.publish_shifts(&dsp, "job-1", &read).unwrap();
    let sunday = |shift: &Shift| (shift.driver_id.clone(), shift.kind, shift.start_minute);
    let day = offered.day(&db, &dsp, "2026-11-22").unwrap().unwrap();
    assert_eq!(day.read_at, 1_790_830_800_000);
    assert_eq!(
        day.shifts.iter().map(sunday).collect::<Vec<_>>(),
        [
            ("driver-4".to_owned(), Kind::Working, 630),
            ("driver-5".to_owned(), Kind::Working, 660),
        ]
    );
    assert!(day.shifts.iter().all(|shift| shift.published));
    assert_eq!(day.shifts[0].end_minute, 1230);
    read.finished_at += 1;
    read.assignments
        .retain(|a| a.date != "2026-11-22" || a.transporter_id != "driver-4");
    let ended = read
        .assignments
        .iter_mut()
        .find(|a| a.date == "2026-11-22")
        .unwrap();
    ended.status = "INACTIVE".into();
    db.publish_shifts(&dsp, "job-2", &read).unwrap();
    let day = offered.day(&db, &dsp, "2026-11-22").unwrap().unwrap();
    assert_eq!((day.read_at, day.shifts), (1_790_830_800_001, vec![]));
    // A backup and a day off say so.
    let kinds = |day: &str| {
        let day = offered.day(&db, &dsp, day).unwrap().unwrap();
        day.shifts.iter().map(|s| s.kind).collect::<Vec<_>>()
    };
    assert!(kinds("2026-11-18").contains(&Kind::Backup));
    assert!(kinds("2026-11-21").contains(&Kind::Off));

    // A read asked for now is queued once for its key, as nobody's, once Amazon is connected.
    let asked = offered.read_again(&db, &dsp, "reminder:2026-11-21");
    assert_eq!(asked.unwrap_err().code, "connection_required");
    db.connect_demo(&dsp, dispatch_cortex::PROVIDER, "Amazon")
        .unwrap();
    for _ in 0..2 {
        offered
            .read_again(&db, &dsp, "reminder:2026-11-21")
            .unwrap();
    }
    let queued = db
        .recent_jobs_of(&dsp, dispatch_cortex::shifts::JOB_KIND)
        .unwrap();
    assert_eq!(queued.len(), 1);

    let owner = testing::a_user(&db);
    db.set_feature(&dsp, "shifts", false, &owner).unwrap();
    assert!(
        dispatch_shifts_contract::for_dsp(&db, &dsp)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_driver_amazon_marks_unavailable_is_off_however_it_assigns_them() {
    testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, db, dsp) = testing::bootstrapped();
    station(&db, &dsp);
    let mut read = week_on(&db, &dsp, "2026-11-18", 1_790_830_800_000);
    let mut wednesday = |driver: &str, kind: &str, shift_type: &str| {
        let assignment = read
            .assignments
            .iter_mut()
            .find(|a| a.date == "2026-11-18" && a.transporter_id == driver)
            .unwrap();
        (assignment.kind, assignment.shift_type) = (kind.into(), shift_type.into());
    };
    wednesday("driver-1", "PRIMARY", "UNAVAILABLE");
    wednesday("driver-4", "TIMEOFF", "UNAVAILABLE");
    // A type Amazon adds later is neither work nor off.
    wednesday("driver-5", "PRIMARY", "TRAINING");
    wednesday("driver-2", "TIMEOFF", "TRAINING");
    db.publish_shifts(&dsp, "job-1", &read).unwrap();
    let day = dispatch_shifts_contract::for_dsp(&db, &dsp)
        .unwrap()
        .expect("Schedules is on")
        .day(&db, &dsp, "2026-11-18")
        .unwrap()
        .unwrap();
    assert_eq!(
        day.shifts
            .iter()
            .map(|shift| (shift.driver_id.as_str(), shift.kind))
            .collect::<Vec<_>>(),
        [("driver-1", Kind::Off), ("driver-4", Kind::Off)]
    );
}
