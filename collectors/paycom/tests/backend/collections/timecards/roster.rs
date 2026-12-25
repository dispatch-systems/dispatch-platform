use super::*;
use crate::timecards::PeriodSync;
fn body() -> Value {
    let mut body = json!({});
    for key in FIELDS {
        body[*key] = Value::Null;
    }
    body["eeCodes"] = json!(["AA01", "BB02"]);
    body["startDate"] = json!("2026-08-30");
    body["endDate"] = json!("2026-09-12");
    body["isAdvancedFilterApplied"] = json!(true);
    body["onlyBorrowedEmployees"] = json!(false);
    body
}
#[test]
fn rejects_partial_rosters_and_selects_timezone_date_period() -> Result<()> {
    let (selected, period, _) = selected_body(&body(), date("2026-09-16")?)?;
    assert_eq!(period["start"], "2026-09-13");
    assert_eq!(period["end"], "2026-09-26");
    assert_eq!(selected["isAdvancedFilterApplied"], false);
    let (_, historical, _) = selected_body(&body(), date("2026-01-10")?)?;
    assert_eq!(historical["start"], "2026-01-04");
    assert_eq!(historical["end"], "2026-01-17");
    for (key, value) in [
        ("q", json!("driver")),
        ("take", json!(1)),
        ("skip", json!(1)),
        ("onlyBorrowedEmployees", json!(true)),
        ("isAdvancedFilterApplied", Value::Null),
        ("eeCodes", json!(["AA01", "aa01"])),
        ("newFilter", Value::Null),
    ] {
        let mut body = body();
        body[key] = value;
        assert!(selected_body(&body, date("2026-09-16")?).is_err());
    }
    let mut missing = body();
    missing.as_object_mut().unwrap().remove("selectedColumns");
    assert!(selected_body(&missing, date("2026-09-16")?).is_err());
    assert!(codes(&json!(["AA01", "aa01"]), "request_codes").is_err());
    Ok(())
}
// The page's address can carry its session, and its text names people.
#[test]
fn a_roster_never_asked_for_is_noted_by_labels_alone() {
    let seen = |url: &str| {
        json!({"state":"pending","reason":"page_loading",
            "snapshot":{"url":url,"title":"Fixture Manager","text":"Fixture Driver"}})
    };
    let search = seen(
        "https://www.paycomonline.net/v4/cl/web.php/timecardsearch/index?session_nonce=fixture",
    );
    assert_eq!(
        standing(&search, &json!(0)),
        json!({"page":"timecardsearch","state":"pending","reason":"page_loading","asked":0})
    );
    let elsewhere =
        seen("https://www.paycomonline.net/v4/cl/fixture?next=/v4/cl/web.php/timecardsearch/index");
    assert_eq!(
        standing(&elsewhere, &Value::Null),
        json!({"page":"other","state":"pending","reason":"page_loading","asked":null})
    );
}
fn row(code: &str) -> Value {
    json!({"employeeCode":code,"fullName":format!("Fixture {code}"),"eestatus":"A",
        "allocation":{"selections":[
            {"categoryName":"Department","isDepartment":true,"code":"D","description":"Driver"},
            {"categoryName":"Delivery Station Code","isDepartment":false,"code":"S","description":"Station"}]},
        "position":"Driver","payClassCode":"Driver","terminalCode":"S","payType":"Hourly",
        "primarySupervisor":"Fixture Manager","missingPunches":0,
        "totals":{"totalHours":16,"otHours":0},"approvalPercentages":{"employee":100,"supervisor":100}})
}
fn roster(rows: Vec<Value>) -> (Value, BTreeSet<String>) {
    let codes = rows
        .iter()
        .map(|row| s(row, "employeeCode").to_owned())
        .collect::<Vec<_>>();
    let expected = codes.iter().cloned().collect();
    (json!({"eeCodes":codes,"employees":rows}), expected)
}
// One person Paycom lists oddly is read or left out on their own; only a response that
// isn't the roster asked for refuses everyone.
#[test]
fn an_odd_row_leaves_the_rest_of_the_roster_read() -> Result<()> {
    let mut unplaced = row("BB02");
    unplaced["allocation"]["selections"] = json!([
        {"categoryName":"Department","isDepartment":true,"code":"D","description":"Driver"}]);
    unplaced["position"] = Value::Null;
    unplaced["primarySupervisor"] = Value::Null;
    let mut pending = row("CC03");
    pending["eestatus"] = json!("P");
    let mut unnamed = row("DD04");
    unnamed["fullName"] = json!(" ");
    let (raw, expected) = roster(vec![row("AA01"), unplaced, pending, unnamed]);
    let read = employees(&raw, &expected)?;
    assert_eq!(read.len(), 2);
    assert_eq!(
        read[0],
        json!({"code":"AA01","name":"Fixture AA01","department":"Driver","position":"Driver","station":"S","active":true})
    );
    assert_eq!(
        read[1],
        json!({"code":"BB02","name":"Fixture BB02","department":"Driver","position":"","station":"","active":true})
    );

    let (mut raw, expected) = roster(vec![row("AA01"), row("BB02")]);
    raw["employees"].as_array_mut().unwrap().pop();
    assert_eq!(
        employees(&raw, &expected).unwrap_err().code,
        "roster_not_complete"
    );
    // Paycom listing someone other than who was asked for names both, for the owner to find.
    let (mut raw, expected) = roster(vec![row("AA01"), row("BB02")]);
    raw["eeCodes"] = json!(["AA01", "CC03"]);
    let (refused, events) =
        dispatch_core::foundation::observability::recorded(|| employees(&raw, &expected));
    assert!(refused.is_err());
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "paycom.roster_codes"
                && event["fields"] == json!({"missing":["BB02"],"added":["CC03"]}))
    );
    // Someone asked for with no row of their own, such as a new hire, is left out and named;
    // more than one in twenty is not the roster asked for.
    let asked = (0..20).map(|n| row(&format!("A{n:03}"))).collect();
    let (mut raw, expected) = roster(asked);
    for gone in 1..=2 {
        raw["eeCodes"].as_array_mut().unwrap().pop();
        raw["employees"].as_array_mut().unwrap().pop();
        let (read, events) =
            dispatch_core::foundation::observability::recorded(|| employees(&raw, &expected));
        let missing = (20 - gone..20)
            .map(|n| format!("A{n:03}"))
            .collect::<Vec<_>>();
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "paycom.roster_codes"
                    && event["fields"] == json!({"missing":missing,"added":[]}))
        );
        match gone {
            1 => assert_eq!(read?.len(), 19),
            _ => assert!(read.is_err()),
        }
    }
    let (mut raw, expected) = roster(vec![row("AA01"), row("BB02")]);
    // Something other than a code in a code's place is logged by its kind alone.
    raw["eeCodes"] = json!(["AA01", "a@example.test"]);
    let (_, events) =
        dispatch_core::foundation::observability::recorded(|| employees(&raw, &expected));
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "paycom.roster_codes"
                && event["fields"] == json!({"invalid":{"kind":"text","length":14}}))
    );
    let (mut raw, expected) = roster(vec![row("AA01"), row("BB02")]);
    raw["employees"][1]["employeeCode"] = json!("AA01");
    assert!(employees(&raw, &expected).is_err());
    let mut alone = row("AA01");
    alone["eestatus"] = json!("T");
    let (raw, expected) = roster(vec![alone]);
    assert!(employees(&raw, &expected).is_err());
    Ok(())
}
#[test]
fn requested_days_keep_the_cycle_observed_in_paycom() -> Result<()> {
    let mut observed = body();
    observed["startDate"] = json!("2026-09-06");
    observed["endDate"] = json!("2026-09-19");
    for (day, from, to) in [
        ("2026-09-05", "2026-08-23", "2026-09-05"),
        ("2026-09-06", "2026-09-06", "2026-09-19"),
        ("2026-09-19", "2026-09-06", "2026-09-19"),
        ("2026-09-20", "2026-09-20", "2026-10-03"),
        ("2025-12-31", "2025-12-28", "2026-01-10"),
        ("2026-03-08", "2026-03-08", "2026-03-21"),
        ("2028-02-29", "2028-02-20", "2028-03-04"),
    ] {
        let (selected, period, _) = selected_body(&observed, date(day)?)?;
        assert_eq!(selected["startDate"], from);
        assert_eq!(selected["endDate"], to);
        assert_eq!(period["dates"].as_array().unwrap().len(), 14);
        assert_eq!(period["dates"][0], from);
        assert_eq!(period["dates"][13], to);
    }
    Ok(())
}

// Scope and roster union belong here; native coverage proves these employees actually
// reach their authorized pages. Ordinary active-roster validation remains unchanged.
#[test]
fn full_period_requests_include_known_unlisted_employees_and_require_every_day() -> Result<()> {
    let request = json!({"allEmployees":true,"from":"2026-09-06","to":"2026-09-19"});
    let scope = PeriodSync::parse(&request)?.unwrap();
    assert!(PeriodSync::parse(&json!({}))?.is_none());
    for change in [
        json!({"allEmployees":false,"from":"2026-09-06","to":"2026-09-19"}),
        json!({"allEmployees":true,"from":"2026-09-06","to":"2026-09-20"}),
        json!({"allEmployees":true,"from":"2026-09-06","to":"2026-09-19","employeeCode":"AA01"}),
        json!({"allEmployees":true,"from":"2026-09-06","to":"2026-09-19","date":"2026-09-06"}),
    ] {
        assert!(PeriodSync::parse(&change).is_err());
    }
    let future = PeriodSync {
        all_employees: true,
        from: "2999-01-06".into(),
        to: "2999-01-19".into(),
    };
    assert!(future.date("UTC").is_err());
    let capture = scope.fixture("UTC")?;
    scope.validate_capture(&capture)?;
    let mut incomplete = capture.clone();
    incomplete["timecards"].as_array_mut().unwrap().pop();
    assert_eq!(
        scope.validate_capture(&incomplete).unwrap_err().code,
        "timecard_identity_mismatch"
    );
    let different = PeriodSync {
        all_employees: true,
        from: "2026-08-23".into(),
        to: "2026-09-05".into(),
    };
    assert_eq!(
        different.validate_capture(&capture).unwrap_err().code,
        "timecard_identity_mismatch"
    );
    let active = json!({"code":"AA01","name":"Current name","department":"Driver","position":"Driver","station":"S","active":true});
    let mut older = active.clone();
    older["name"] = json!("Previous name");
    let mut missing = active.clone();
    missing["code"] = json!("BB02");
    let employees = with_known_employees(
        vec![active.clone()],
        &[older, missing],
        &scope.period().provider_period()?,
    )?;
    assert_eq!(employees.len(), 2);
    assert_eq!(employees[0], active);
    assert_eq!(employees[1]["code"], "BB02");
    assert_eq!(employees[1]["active"], false);
    Ok(())
}
