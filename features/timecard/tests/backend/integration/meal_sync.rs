use dispatch_core::testing as common;
use dispatch_core::{
    accounts::Asker,
    collection::{api::jobs::PublicJob, registry::Provider},
    db::{Store, s},
};
use dispatch_cortex::{self as cortex, discovery::Scope, meals};
use dispatch_paycom as paycom;
use dispatch_timecard::TimecardStore;
use jiff::ToSpan;
use serde_json::{Value, json};

/// Timecard, the Driver Match it joins drivers through, and both collectors it keeps.
fn install() {
    super::install();
}

fn fixture() -> (tempfile::TempDir, Store, String, String) {
    let (root, db, id) = common::bootstrapped();
    let name = db.find_dsp(&id).unwrap().name;
    common::set_dsp(&db, &id, &name, "America/Los_Angeles").unwrap();
    let actor = common::a_user(&db);
    (root, db, id, actor)
}
fn enable(db: &Store, id: &str, provider: Provider) {
    common::ready_connection(db, id, provider).unwrap();
}
fn seed(db: &Store, id: &str, date: &str, index: usize) {
    let timezone = db.find_dsp(id).unwrap().timezone;
    let scope = Scope {
        date: date.into(),
        station: format!("DEM{index}"),
        service_area_id: format!("area-{index}"),
        provider: "provider-demo".into(),
        timezone,
    };
    db.publish_meals(
        id,
        &format!("seed-{date}-{index}"),
        &meals::fixture(&scope),
        &scope,
    )
    .unwrap();
}
fn jobs(db: &Store, id: &str) -> Vec<PublicJob> {
    db.recent_jobs(Some(id)).unwrap()
}
#[test]
fn first_sync_discovers_from_tenant_profile_and_replays_after_publication() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    enable(&db, &id, cortex::PROVIDER);
    db.set_profile(&id, json!({"stationCode":"TST1", "abbreviation":"NLOG"}))
        .unwrap();
    assert_eq!(
        serde_json::to_value(db.meal_sync_status(&id, "2026-01-11").unwrap()).unwrap()["scopeAvailable"],
        true
    );
    let queued = db
        .enqueue_meal_sync(&id, actor, "first:ñ", "2026-01-11")
        .unwrap();
    assert_eq!(queued["jobs"].as_array().unwrap().len(), 2);
    let row = db.job_row(s(&queued["jobs"][1], "id"), Some(&id)).unwrap();
    let request: Value = serde_json::from_str(&row.request).unwrap();
    assert_eq!(request["station"], "TST1");
    assert_eq!(request["dspAbbreviation"], "NLOG");
    assert_eq!(request["dspName"], db.find_dsp(&id).unwrap().name);
    assert!(request.get("serviceAreaId").is_none());
    db.cancel_dsp(&id).unwrap();
    seed(&db, &id, "2026-01-11", 1);
    seed(&db, &id, "2026-01-11", 2);
    let replay = db
        .enqueue_meal_sync(&id, actor, "first:ñ", "2026-01-11")
        .unwrap();
    for index in 0..2 {
        assert_eq!(queued["jobs"][index]["id"], replay["jobs"][index]["id"]);
    }
    assert_eq!(jobs(&db, &id).len(), 2);
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "first:ñ", "2026-01-12")
            .unwrap_err()
            .code,
        "idempotency_conflict"
    );
}
#[test]
fn combined_sync_reuses_tenant_scope_records_date_and_is_idempotent() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    enable(&db, &id, cortex::PROVIDER);
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "first", "2026-01-11")
            .unwrap_err()
            .code,
        "meal_sync_scope_required"
    );
    assert!(jobs(&db, &id).is_empty());
    seed(&db, &id, "2026-01-10", 1);
    let queued = db
        .enqueue_meal_sync(&id, actor, "first", "2026-01-11")
        .unwrap();
    assert_eq!(queued["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(
        queued,
        db.enqueue_meal_sync(&id, actor, "first", "2026-01-11")
            .unwrap()
    );
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "first", "2026-01-12")
            .unwrap_err()
            .code,
        "idempotency_conflict"
    );
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "second", "2026-01-11")
            .unwrap_err()
            .code,
        "sync_in_progress"
    );
    for job in queued["jobs"].as_array().unwrap() {
        let row = db.job_row(s(job, "id"), Some(&id)).unwrap();
        let request: Value = serde_json::from_str(&row.request).unwrap();
        assert_eq!(request["date"], "2026-01-11");
        if row.kind.as_str() == "cortex.meal_breaks.collect" {
            assert_eq!(request["serviceAreaId"], "area-1");
            assert_eq!(request["timezone"], "America/Los_Angeles");
        }
    }
    let status = serde_json::to_value(db.meal_sync_status(&id, "2026-01-11").unwrap()).unwrap();
    assert_eq!(status["paycom"]["active"], true);
    assert_eq!(status["flex"]["active"], true);
    assert_eq!(status["flex"]["collectedAt"], Value::Null);
    db.cancel_dsp(&id).unwrap();
    common::set_status_of_kind(&db, "cortex.meal_breaks.collect", "failed").unwrap();
    common::set_status_of_kind(&db, "paycom.collect", "succeeded").unwrap();
    let status = serde_json::to_value(db.meal_sync_status(&id, "2026-01-11").unwrap()).unwrap();
    assert_eq!(status["flex"]["job"]["status"], "failed");
    assert_eq!(status["paycom"]["job"]["status"], "succeeded");
    assert_eq!(
        serde_json::to_value(db.meal_sync_status(&id, "2026-01-12").unwrap()).unwrap()["flex"]["job"],
        Value::Null
    );
}
#[test]
fn invalid_dates_missing_connections_and_capacity_never_queue_half_a_sync() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    seed(&db, &id, "2026-01-10", 1);
    enable(&db, &id, paycom::PROVIDER);
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "missing", "2026-01-10")
            .unwrap_err()
            .code,
        "meal_sync_flex_required"
    );
    enable(&db, &id, cortex::PROVIDER);
    for date in ["2026-02-30", "2099-01-01", "2026-1-10", "1999-12-31"] {
        assert_eq!(
            db.enqueue_meal_sync(&id, actor, "invalid", date)
                .unwrap_err()
                .code,
            "invalid_date"
        );
    }
    assert!(jobs(&db, &id).is_empty());
    for i in 2..=15 {
        seed(&db, &id, "2026-01-10", i);
    }
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "full", "2026-01-10")
            .unwrap_err()
            .code,
        "queue_full"
    );
    assert!(jobs(&db, &id).is_empty());
    assert_eq!(
        db.enqueue_paycom_date(&id, Some(actor), "day", "2026-01-09")
            .unwrap()["kind"],
        "paycom.collect"
    );
    assert_eq!(
        serde_json::to_value(db.meal_sync_status(&id, "2026-01-10").unwrap()).unwrap()["paycom"]["active"],
        true
    );
    assert_eq!(
        json!({"date":"2026-01-09"}),
        serde_json::from_str::<Value>(&db.job_row(&jobs(&db, &id)[0].id, None).unwrap().request)
            .unwrap()
    );
}

#[test]
fn employee_period_batches_all_proven_scopes_without_an_employee_or_station_job_limit() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    let zone = db.find_dsp(&id).unwrap().timezone;
    db.publish_timecards(&id, &paycom::fixtures::fixture(&zone).unwrap())
        .unwrap();
    let latest = db.timecard_period(&id, None, None, None).unwrap();
    let period = latest.shift(-1).unwrap();
    enable(&db, &id, paycom::PROVIDER);
    enable(&db, &id, cortex::PROVIDER);
    // No single day holds all scope identities. Every day in the period must collect
    // their union, including a station not yet collected for this period.
    for index in 1..=5 {
        let date = (period.start().unwrap() + (index as i64).days()).to_string();
        seed(&db, &id, &date, index);
    }
    seed(&db, &id, &period.shift(-1).unwrap().from, 6);
    // The latest period can sync using earlier stations before its first collection.
    let status = db.employee_sync_status(&id, &latest, None).unwrap();
    assert!(status.scope_available);
    // A key may begin with the last character there is, and is still found by what it
    // begins with.
    let key = "\u{10ffff}period:ñ";
    let queued = db.enqueue_employee_sync(&id, actor, key, &period).unwrap();
    assert_eq!(queued.paycom.total, 1);
    assert_eq!(queued.cortex.total, 14);
    assert_eq!(jobs(&db, &id).len(), 15);
    assert_eq!(queued.through, period.to);
    let paycom: Value = serde_json::from_str(
        &db.job_row(&queued.paycom.jobs[0].id, Some(&id))
            .unwrap()
            .request,
    )
    .unwrap();
    assert_eq!(
        paycom,
        json!({"allEmployees":true,"from":period.from,"to":period.to})
    );
    let mut dates = Vec::new();
    for job in &queued.cortex.jobs {
        let value: Value =
            serde_json::from_str(&db.job_row(&job.id, Some(&id)).unwrap().request).unwrap();
        let request = meals::DayRequest::parse(&value).unwrap().unwrap();
        assert_eq!(request.scope_requests.len(), 6);
        assert!(
            value["scopeRequests"]
                .as_array()
                .unwrap()
                .iter()
                .all(|scope| scope["date"] == request.date)
        );
        dates.push(request.date);
    }
    assert_eq!(dates.first().unwrap(), &period.from);
    assert_eq!(dates.last().unwrap(), &period.to);
    db.cancel_dsp(&id).unwrap();
    seed(&db, &id, &period.from, 7);
    let replay = db.enqueue_employee_sync(&id, actor, key, &period).unwrap();
    assert_eq!(queued.paycom.jobs[0].id, replay.paycom.jobs[0].id);
    assert_eq!(
        queued
            .cortex
            .jobs
            .iter()
            .map(|job| &job.id)
            .collect::<Vec<_>>(),
        replay
            .cortex
            .jobs
            .iter()
            .map(|job| &job.id)
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        db.enqueue_employee_sync(&id, actor, key, &latest)
            .unwrap_err()
            .code,
        "idempotency_conflict"
    );
    // A new batch whose key extends this one holds the sync lock, but its jobs
    // don't belong to the earlier period.
    db.enqueue_employee_sync(&id, actor, &format!("{key}:next"), &latest)
        .unwrap();
    common::set_dsp(&db, &id, "Renamed Logistics", &zone).unwrap();
    let found = db.employee_sync_status(&id, &period, None).unwrap();
    assert_eq!(found.request_id.as_deref(), Some(key));
    assert!(found.active && !found.paycom.active && !found.cortex.active);
    assert_eq!(found.paycom.total, 1);
    assert_eq!(found.cortex.total, 14);
    assert!(
        found
            .paycom
            .jobs
            .iter()
            .chain(&found.cortex.jobs)
            .all(|job| job.dsp_name == "Renamed Logistics")
    );
}

#[test]
fn employee_period_sync_reserves_both_sources_and_retains_cutoff_and_all_day_outcomes() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    let zone = db.find_dsp(&id).unwrap().timezone;
    db.publish_timecards(&id, &paycom::fixtures::fixture(&zone).unwrap())
        .unwrap();
    let period = db.timecard_period(&id, None, None, None).unwrap();
    enable(&db, &id, paycom::PROVIDER);
    assert_eq!(
        db.enqueue_employee_sync(&id, actor, "limited", &period)
            .unwrap_err()
            .code,
        "meal_sync_flex_required"
    );
    assert!(jobs(&db, &id).is_empty());
    enable(&db, &id, cortex::PROVIDER);
    assert_eq!(
        db.enqueue_employee_sync(&id, actor, "limited", &period)
            .unwrap_err()
            .code,
        "meal_sync_scope_required"
    );
    assert!(jobs(&db, &id).is_empty());
    db.set_profile(&id, json!({"stationCode":"TST1","abbreviation":"TEST"}))
        .unwrap();
    let queued = db
        .enqueue_employee_sync(&id, actor, "limited", &period)
        .unwrap();
    let today = db.local_date(&id).unwrap();
    assert_eq!(queued.through, today);
    let through = today.parse::<jiff::civil::Date>().unwrap();
    let days = (through - period.start().unwrap()).get_days() as usize + 1;
    assert_eq!(queued.cortex.total, days);
    let dates: Vec<_> = queued
        .cortex
        .jobs
        .iter()
        .map(|job| {
            let value: Value =
                serde_json::from_str(&db.job_row(&job.id, Some(&id)).unwrap().request).unwrap();
            assert!(value["scopeRequests"][0].get("serviceAreaId").is_none());
            value["date"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(dates.last().unwrap(), &today);
    common::set_every_status(&db, "succeeded").unwrap();
    common::set_job_status(&db, &queued.cortex.jobs[0].id, "failed").unwrap();
    let failed = db.employee_sync_status(&id, &period, None).unwrap();
    assert!(!failed.complete && !failed.active);
    assert_eq!(failed.cortex.failed, 1);
    assert_eq!(failed.cortex.completed, days - 1);
    assert!(failed.cortex.progress < 100);
    // A later successful date must never hide this failed first date.
    common::set_job_status(&db, &queued.cortex.jobs[0].id, "waiting_verification").unwrap();
    let active = db.employee_sync_status(&id, &period, None).unwrap();
    assert!(active.active && active.cortex.active && !active.complete);
    assert_eq!(
        db.enqueue_employee_sync(&id, actor, "overlap", &period)
            .unwrap_err()
            .code,
        "sync_in_progress"
    );
    common::set_job_status(&db, &queued.cortex.jobs[0].id, "cancelled").unwrap();
    let cancelled = db
        .employee_sync_status(&id, &period, Some("limited"))
        .unwrap();
    assert_eq!(cancelled.cortex.cancelled, 1);
    assert!(!cancelled.complete);
    common::set_job_status(&db, &queued.cortex.jobs[0].id, "succeeded").unwrap();
    let complete = db.employee_sync_status(&id, &period, None).unwrap();
    assert!(complete.complete);
    assert_eq!(complete.paycom.progress, 100);
    assert_eq!(complete.cortex.progress, 100);
}

#[test]
fn successful_station_does_not_hide_a_failed_station_in_the_same_sync() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    enable(&db, &id, cortex::PROVIDER);
    seed(&db, &id, "2026-01-10", 1);
    seed(&db, &id, "2026-01-10", 2);
    let result = db
        .enqueue_meal_sync(&id, actor, "stations", "2026-01-11")
        .unwrap();
    common::set_every_status(&db, "succeeded").unwrap();
    let flex = s(&result["jobs"][1], "id");
    common::set_job_status(&db, flex, "failed").unwrap();
    common::set_job_created(&db, flex, "2026-01-01").unwrap();
    let status = serde_json::to_value(db.meal_sync_status(&id, "2026-01-11").unwrap()).unwrap();
    assert_eq!(status["flex"]["job"]["status"], "failed");
    assert_eq!(status["flex"]["active"], false);
    assert_eq!(status["paycom"]["job"]["status"], "succeeded");
}

#[test]
fn a_scheduled_paycom_job_counts_only_for_the_days_of_the_pay_period_it_ran_in() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    let zone = "America/Chicago";
    common::set_dsp(&db, &id, "Northline Logistics", zone).unwrap();
    db.publish_timecards(&id, &paycom::fixtures::fixture(zone).unwrap())
        .unwrap();
    let scheduled = db.enqueue_timecards(&id, Some(actor), "scheduled").unwrap();
    common::set_job_status(&db, s(&scheduled, "id"), "failed").unwrap();
    let latest = db.timecard_period(&id, None, None, None).unwrap();
    // The newest period collected, the one before it, and the next, whose first job failed.
    let periods = [-1, 0, 1].map(|periods| latest.shift(periods).unwrap());
    for ran in &periods {
        // The evening of its last day where the DSP is, by when it's the day after on UTC.
        let evening = format!("{}T03:00:00.000Z", ran.shift(1).unwrap().from);
        common::set_job_created(&db, s(&scheduled, "id"), &evening).unwrap();
        for viewed in &periods {
            for date in [&viewed.from, &viewed.to] {
                let status = serde_json::to_value(db.meal_sync_status(&id, date).unwrap()).unwrap();
                assert_eq!(
                    status["paycom"]["job"]["status"] == "failed",
                    viewed == ran,
                    "a job of {} seen on {date}",
                    ran.from
                );
            }
        }
    }
}

#[test]
fn a_paycom_job_counts_for_every_day_of_the_pay_period_it_read_but_not_for_one_persons() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    let zone = "America/Chicago";
    common::set_dsp(&db, &id, "Northline Logistics", zone).unwrap();
    db.publish_timecards(&id, &paycom::fixtures::fixture(zone).unwrap())
        .unwrap();
    let latest = db.timecard_period(&id, None, None, None).unwrap();
    // No scheduled job ran in this one: each of these was asked for since, one after another.
    let period = latest.shift(-2).unwrap();
    let another_day = (period.start().unwrap() + 3.days()).to_string();
    let requests = [
        json!({"allEmployees":true,"from":period.from,"to":period.to}),
        json!({"date":another_day}),
        json!({"employeeCode":"E001","from":period.from,"to":period.to}),
    ];
    let mut queued = Vec::new();
    let mut shown = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        let key = format!("asked-{index}");
        let job = db
            .enqueue_for(&id, Some(actor), &key, paycom::PROVIDER, request)
            .unwrap();
        let job = s(&job, "id").to_owned();
        common::set_job_status(&db, &job, "succeeded").unwrap();
        let created = format!("{}T1{index}:00:00.000Z", latest.from);
        common::set_job_created(&db, &job, &created).unwrap();
        queued.push(json!(job));
        shown.push([&period.from, &period.to].map(|date| {
            serde_json::to_value(db.meal_sync_status(&id, date).unwrap()).unwrap()["paycom"]["job"]
                ["id"]
                .clone()
        }));
    }
    let [everyone, dated, _] = &queued[..] else {
        unreachable!()
    };
    assert_eq!(
        shown,
        [everyone, dated, dated].map(|job| [job.clone(), job.clone()])
    );
}

#[test]
fn status_reads_allow_a_viewer_date_ahead_of_the_dsp_but_collection_does_not() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    let tomorrow = (dispatch_core::foundation::clock::local(
        &jiff::tz::TimeZone::UTC,
        dispatch_core::db::now(),
    )
    .date()
        + 1.days())
    .to_string();
    assert_eq!(
        serde_json::to_value(db.meal_sync_status(&id, &tomorrow).unwrap()).unwrap()["date"],
        tomorrow
    );
    assert_eq!(
        db.enqueue_meal_sync(&id, actor, "future", &tomorrow)
            .unwrap_err()
            .code,
        "invalid_date"
    );
    assert_eq!(
        db.meal_sync_status(&id, "2026-02-30").unwrap_err().code,
        "invalid_date"
    );
}

#[test]
fn a_manual_sync_holds_its_providers_until_their_jobs_stop_and_keeps_its_date() {
    install();
    let (_root, db, id, actor) = fixture();
    let actor = Asker::from(actor.as_str());
    enable(&db, &id, paycom::PROVIDER);
    enable(&db, &id, cortex::PROVIDER);
    seed(&db, &id, "2026-01-10", 1);
    let original = db
        .enqueue_meal_sync(&id, actor, "original", "2026-01-11")
        .unwrap();
    let paycom = s(&original["jobs"][0], "id");
    let flex = s(&original["jobs"][1], "id");
    common::set_job_status(&db, paycom, "succeeded").unwrap();
    let scope = Scope {
        date: "2026-01-12".into(),
        station: "DEM1".into(),
        service_area_id: "area-1".into(),
        provider: "provider-demo".into(),
        timezone: "America/Los_Angeles".into(),
    };
    for status in ["queued", "running", "waiting_verification"] {
        common::set_job_status(&db, flex, status).unwrap();
        let viewed = serde_json::to_value(db.meal_sync_status(&id, "2026-01-12").unwrap()).unwrap();
        assert_eq!(viewed["date"], "2026-01-12");
        assert_eq!(viewed["flex"]["jobDate"], "2026-01-11");
        assert_eq!(viewed["flex"]["active"], true);
        assert_eq!(viewed["paycom"]["active"], false);
        assert_eq!(viewed["flex"]["collectedAt"], Value::Null);
        // A request from Cortex waits for the batch's Cortex job; one from Paycom alone, whose
        // job finished, is queued.
        for rejected in [
            db.enqueue_meals(&id, Some(actor), "flex-only", &scope),
            db.enqueue_meal_sync(&id, actor, "other-day", "2026-01-12"),
        ] {
            assert_eq!(rejected.unwrap_err().code, "sync_in_progress");
        }
        let timecards = db
            .enqueue_timecards(&id, Some(actor), &format!("during-{status}"))
            .unwrap();
        assert_eq!(timecards["status"], "queued");
        db.cancel(s(&timecards, "id"), &id).unwrap();
        // Retrying an accepted request returns its jobs without starting another sync.
        let before = jobs(&db, &id).len();
        let replay = db
            .enqueue_meal_sync(&id, actor, "original", "2026-01-11")
            .unwrap();
        assert_eq!(replay["jobs"][0]["id"], paycom);
        assert_eq!(replay["jobs"][1]["id"], flex);
        assert_eq!(jobs(&db, &id).len(), before);
    }
    for status in ["succeeded", "failed", "cancelled"] {
        common::set_job_status(&db, flex, status).unwrap();
        assert_eq!(
            serde_json::to_value(db.meal_sync_status(&id, "2026-01-12").unwrap()).unwrap()["flex"]
                ["active"],
            false
        );
        let next = db
            .enqueue_meals(&id, Some(actor), &format!("after-{status}"), &scope)
            .unwrap();
        assert_eq!(next["status"], "queued");
        db.cancel(s(&next, "id"), &id).unwrap();
    }
}
