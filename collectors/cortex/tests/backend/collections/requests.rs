//! What a job's request alone settles: its kind of job, the message it shows and what
//! fixture mode answers it with.
use crate::{
    COLLECTOR, associates, daily_performance, dvic, meals, routes, shifts, vans, weekly_scorecard,
};
use dispatch_core::{Result, manifest::Collector};
use serde_json::{Value, json};

/// A request for the station, naming `collection` and what else it asks for.
fn at_station(collection: &str, mut rest: Value) -> Value {
    rest["collection"] = json!(collection);
    rest["station"] = json!("TST1");
    rest["timezone"] = json!("UTC");
    rest["dspName"] = json!("Test");
    rest["dspAbbreviation"] = json!("TEST");
    rest
}
fn meals_scope() -> Value {
    json!({"date":"2020-09-20","station":"TST1","timezone":"UTC",
        "dspName":"Test","dspAbbreviation":"TEST"})
}

struct Case {
    job_kind: &'static str,
    request: Value,
    progress: &'static str,
    /// Where its fixture names the collection, and as what: meals name none.
    named: (&'static str, Value),
    /// The provider of the scope its fixture answers with, if it answers with one.
    provider: Option<&'static str>,
}

#[test]
fn each_collections_request_finds_its_own_job_kind_progress_and_fixture() -> Result<()> {
    let cases = [
        Case {
            job_kind: meals::JOB_KIND,
            request: meals_scope(),
            progress: "Collecting meal breaks",
            named: ("/collection", Value::Null),
            provider: Some("provider-demo"),
        },
        Case {
            job_kind: weekly_scorecard::JOB_KIND,
            request: at_station("weekly_scorecard", json!({"week":"2020-W38"})),
            progress: "Collecting weekly scorecard",
            named: ("/collection", json!("weekly_scorecard")),
            provider: Some("company-fixture"),
        },
        Case {
            job_kind: daily_performance::JOB_KIND,
            request: at_station("daily_performance", json!({"dates":["2020-09-20"]})),
            progress: "Collecting daily performance",
            named: ("/days/0/collection", json!("daily_performance")),
            provider: Some("company-fixture"),
        },
        Case {
            job_kind: routes::JOB_KIND,
            request: at_station("routes", json!({"date":"2020-09-20"})),
            progress: "Collecting routes",
            named: ("/collection", json!("routes")),
            provider: Some("provider-demo"),
        },
        Case {
            job_kind: dvic::JOB_KIND,
            request: at_station("dvic", json!({"weeks":["2020-W38"],"date":"2020-09-20"})),
            progress: "Collecting DVIC",
            named: ("/collection", json!("dvic")),
            provider: Some("company-fixture"),
        },
        Case {
            job_kind: associates::JOB_KIND,
            request: json!({"collection":"associates","dspAbbreviation":"TEST"}),
            progress: "Collecting the roster",
            named: ("/collection", json!("associates")),
            provider: None,
        },
        Case {
            job_kind: vans::JOB_KIND,
            request: json!({"collection":"vans","dspAbbreviation":"TEST"}),
            progress: "Collecting vans",
            named: ("/collection", json!("vans")),
            provider: None,
        },
        Case {
            job_kind: shifts::JOB_KIND,
            request: at_station("shifts", json!({"date":"2020-09-20"})),
            progress: "Collecting schedules",
            named: ("/collection", json!("shifts")),
            provider: None,
        },
    ];
    for collection in COLLECTOR.collections() {
        let kind = collection.job_kind;
        let case = cases
            .iter()
            .find(|case| case.job_kind == kind)
            .unwrap_or_else(|| panic!("no request for {kind}"));
        assert_eq!(COLLECTOR.job_kind_for(&case.request), kind);
        assert_eq!(COLLECTOR.progress(&case.request), case.progress);
        let fixture = COLLECTOR.fixture("UTC", &case.request)?;
        let (named, name) = &case.named;
        assert_eq!(
            fixture.data.pointer(named).unwrap_or(&Value::Null),
            name,
            "{kind}"
        );
        let provider = fixture.scope.as_ref().map(|scope| &scope["provider"]);
        assert_eq!(provider, case.provider.map(Value::from).as_ref(), "{kind}");
    }
    Ok(())
}

/// Meals read what names no collection: one station's day, or every station's of a day.
#[test]
fn a_request_naming_no_collection_is_for_meals() -> Result<()> {
    let day = json!({"date":"2020-09-20","scopeRequests":[meals_scope()]});
    assert_eq!(COLLECTOR.job_kind_for(&day), meals::JOB_KIND);
    let fixture = COLLECTOR.fixture("UTC", &day)?;
    assert_eq!(fixture.data["captures"][0]["scope"]["station"], "TST1");
    assert!(fixture.scope.is_none());

    let unknown = at_station("unknown", json!({"date":"2020-09-20"}));
    assert_eq!(COLLECTOR.job_kind_for(&unknown), meals::JOB_KIND);
    assert!(COLLECTOR.fixture("UTC", &unknown).is_err());
    Ok(())
}

#[test]
fn a_request_its_collection_cannot_read_fails_as_that_collections() {
    for (collection, code) in [
        ("weekly_scorecard", "invalid_input"),
        ("daily_performance", "invalid_input"),
        ("routes", "invalid_input"),
        ("dvic", "invalid_dvic_request"),
        ("associates", "invalid_input"),
        ("vans", "invalid_input"),
        ("shifts", "invalid_input"),
    ] {
        let refused = COLLECTOR.fixture("UTC", &json!({"collection":collection}));
        let code_of = refused.err().map(|error| error.code.to_string());
        assert_eq!(code_of.as_deref(), Some(code), "{collection}");
    }
}
