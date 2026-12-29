use super::*;
use crate::{TimecardStore, testing};
use dispatch_paycom::PaycomStore;

#[test]
fn live_selection_keeps_coverage_and_roster_without_refreshing_unmatched_days() -> Result<()> {
    testing::install(
        &[&paycom::COLLECTOR, &dispatch_cortex::COLLECTOR],
        &[&crate::FEATURE],
    );
    let (_root, db, id) = testing::bootstrapped();
    testing::ready_connection(&db, &id, paycom::PROVIDER)?;
    db.enqueue_timecards(&id, None, "live-range")?;
    let job = db.claim_job("worker", |_, _| true)?.unwrap();
    let roster = json!([
        {"code":"E1","name":"Alex"},
        {"code":"E2","name":"Sam"},
        {"code":"E3","name":"Max"}
    ]);
    db.start_live(
        &job.id,
        "worker",
        &json!({"from":"2026-09-06","to":"2026-09-08","roster":roster}),
    )?;
    // No cards yet on the 6th, two on the 7th and only Sam's on the 8th.
    for (index, day) in [(1, 7), (0, 7), (1, 8)] {
        let employee = &roster[index];
        let card = json!({
            "employeeCode":employee["code"],"date":format!("2026-09-{day:02}"),
            "hours":8,"status":"Complete","punches":[{"in":"08:00","out":"16:00","hours":8}]
        });
        db.stage_paycom(&job.id, "worker", employee, &[card])?;
    }
    let read = |codes: Option<&[String]>| {
        daily_sources(
            &db,
            &id,
            "2026-09-05",
            "2026-09-08",
            codes,
            DailyRead::WithRoster,
        )
    };
    let all = read(None)?;
    assert_eq!(all["2026-09-07"].rows.len(), 2);
    assert_eq!(all["2026-09-07"].rows["E1"]["name"], "Alex");
    assert_eq!(all["2026-09-07"].rows["E2"]["name"], "Sam");
    assert_eq!(all["2026-09-08"].rows["E2"]["name"], "Sam");
    let both = ["E2".into(), "E1".into(), "E2".into()];
    let filtered = read(Some(&both))?;
    assert!(filtered.keys().eq(all.keys()));
    for (date, day) in filtered {
        assert_eq!(day.rows, all[&date].rows);
    }
    let selected = ["E3".into(), "E1".into()];
    for (codes, includes_alex) in [
        (&selected[..], true),
        (&selected[..1], false),
        (&["unknown".into()][..], false),
        (&[], false),
    ] {
        let days = read(Some(codes))?;
        assert!(days["2026-09-05"].roster.is_empty());
        for date in ["2026-09-06", "2026-09-07", "2026-09-08"] {
            let day = &days[date];
            assert_eq!(day.roster["E3"]["name"], "Max");
            assert_eq!(day.roster.len(), 3);
            assert_eq!(day.available, date != "2026-09-06");
            let matched = date == "2026-09-07" && includes_alex;
            assert_eq!(day.collected_at.is_some(), matched);
            if matched {
                assert_eq!(day.rows.len(), 1);
                assert_eq!(day.rows["E1"], all[date].rows["E1"]);
            } else {
                assert!(day.rows.is_empty());
            }
        }
    }
    // A corrected card replaces the old one while the same job is still running.
    let corrected = json!({
        "employeeCode":"E1","date":"2026-09-07","hours":7.5,"status":"Complete",
        "punches":[{"in":"08:00","out":"15:30","hours":7.5}]
    });
    db.stage_paycom(&job.id, "worker", &roster[0], &[corrected])?;
    let current = read(Some(&selected))?;
    let card = &current["2026-09-07"].rows["E1"];
    assert_eq!(card["punches"][0]["out"], "15:30");
    assert_eq!(card, &read(None)?["2026-09-07"].rows["E1"]);
    // A running job on the previous connection must no longer supply even coverage.
    testing::change_connection(&db, &id, paycom::PROVIDER)?;
    assert!(read(Some(&selected))?.values().all(|day| {
        !day.available && day.rows.is_empty() && day.roster.is_empty() && day.collected_at.is_none()
    }));
    Ok(())
}
