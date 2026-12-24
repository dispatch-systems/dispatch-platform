use super::*;
use crate::connection::rest::Credentials;
use axum::{Json, Router};
use dispatch_core::collection::browser::http::FIXTURE;

#[test]
fn a_directory_row_reads_as_the_pages_roster_does_with_its_station_from_the_named_category() {
    let categories = [
        json!({"catcode": 1, "catdesc": "Job"}),
        json!({"catcode": "2", "catdesc": "Delivery Station Code"}),
    ];
    assert_eq!(station_category(&categories), Some(2));
    assert_eq!(station_category(&categories[..1]), None);
    let row = json!({"eecode":"A0B1","eename":"Morgan, Avery","firstname":"Avery",
        "lastname":"Morgan","eestatus":"A","deptdesc":"Delivery","cat1":"DRV","cat2":"DCK6"});
    assert_eq!(
        employee(&row, 2).unwrap(),
        json!({"code":"A0B1","name":"Morgan, Avery","department":"Delivery","position":"",
            "station":"DCK6","active":true})
    );
    // Without the full name, the two it has; and a code a path can't carry is refused.
    let mut unnamed = row.clone();
    unnamed["eename"] = json!("");
    assert_eq!(employee(&unnamed, 2).unwrap()["name"], "Avery Morgan");
    let mut unsafe_code = row.clone();
    unsafe_code["eecode"] = json!("../x");
    assert!(
        employee(&unsafe_code, 2)
            .unwrap_err()
            .is(codes::API_UNREADABLE)
    );
    assert_eq!(
        position(&json!({"position":"","position_title":"Driver"})),
        "Driver"
    );
}

#[test]
fn someone_on_both_lists_is_one_person_and_a_list_that_repeats_someone_is_refused() {
    let rows = |codes: &[&str]| -> Vec<Value> {
        codes.iter().map(|code| json!({"eecode":code})).collect()
    };
    let read = |active: &[&str], on_leave: &[&str]| directory(rows(active), rows(on_leave));
    assert_eq!(
        read(&["A", "B"], &["B", "C"]).unwrap(),
        rows(&["A", "B", "C"])
    );
    // Each repeat stands where someone else was missed, whether or not the other list has them.
    for (active, on_leave) in [
        (vec!["A", "A"], vec!["C"]),
        (vec!["A", "B"], vec!["C", "C"]),
        (vec!["A", "B"], vec!["A", "A"]),
        (vec![], vec!["C"]),
    ] {
        assert_eq!(
            read(&active, &on_leave).unwrap_err().code,
            "roster_not_complete"
        );
    }
}

#[test]
fn a_record_gives_a_cell_phone_and_an_email_and_nothing_else_it_holds() {
    let record = json!({"position":"Driver","birthdate":"1990-01-01",
        "primary_phone":"555-010-0001","primary_phone_type":"1",
        "secondary_phone":" 555-010-0002 ","secondary_phone_type":2,
        "personal_email":"avery@example.invalid","work_email":"work@example.invalid"});
    assert_eq!(
        contact("A0B1", &record),
        json!({"employeeCode":"A0B1","phone":"555-010-0002","email":"avery@example.invalid"})
    );
    // A number that isn't a cell phone's is nobody's to be reached on, and an address Paycom
    // left out falls to the one they work by.
    let mut home = record.clone();
    home["secondary_phone_type"] = json!("1");
    home["personal_email"] = json!(null);
    assert_eq!(
        contact("A0B1", &home),
        json!({"employeeCode":"A0B1","phone":"","email":"work@example.invalid"})
    );
    // Nor is text no number or address can be, which would otherwise fail the collection.
    let mut unusable = record.clone();
    unusable["primary_phone"] = json!("5".repeat(65));
    unusable["primary_phone_type"] = json!("2");
    unusable["personal_email"] = json!("avery@");
    assert_eq!(
        contact("A0B1", &unusable),
        json!({"employeeCode":"A0B1","phone":"555-010-0002","email":"work@example.invalid"})
    );
}

#[test]
fn a_pay_period_is_counted_in_fortnights_from_the_anchor_before_it_and_after() {
    let anchor = jiff::civil::date(2026, 9, 6);
    for (date, from, to) in [
        ("2026-09-06", "2026-09-06", "2026-09-19"),
        ("2026-09-19", "2026-09-06", "2026-09-19"),
        ("2026-09-20", "2026-09-20", "2026-10-03"),
        ("2026-09-05", "2026-08-23", "2026-09-05"),
    ] {
        let period = period_of(anchor, date.parse().unwrap());
        assert_eq!(
            (period.from.as_str(), period.to.as_str()),
            (from, to),
            "{date}"
        );
    }
}

#[test]
fn the_punches_asked_for_reach_a_whole_day_either_side_of_the_period() {
    let zone = clock::zone("America/Chicago").unwrap();
    let period = period_of(jiff::civil::date(2026, 9, 6), jiff::civil::date(2026, 9, 6));
    let at = |date: &str, clock: &str| {
        let local = format!("{date}T{clock}").parse().unwrap();
        clock::instant(&zone, local).unwrap() / 1000
    };
    let (from, to) = window(&zone, &period).unwrap();
    // A shift that began the morning before the period, and one from its last evening that
    // ends late the next day: cards place punches that far, so both are read whole.
    for inside in [
        at("2026-09-05", "00:00"),
        at("2026-09-05", "06:00"),
        at("2026-09-20", "23:59"),
    ] {
        assert!((from..=to).contains(&inside), "{inside}");
    }
    assert_eq!(
        (from, to),
        (at("2026-09-05", "00:00"), at("2026-09-21", "00:00"))
    );
}

#[tokio::test]
async fn hours_someone_punched_for_need_an_audit_that_compares_and_none_punched_for_need_none() {
    let period = period_of(jiff::civil::date(2026, 9, 6), jiff::civil::date(2026, 9, 6));
    let card = |punches: Value| json!({"employeeCode":"A001","punches":punches});
    let punched = [card(json!([{"in":"09:01 AM","out":"05:02 PM"}]))];
    let nobody = [card(json!([]))];
    // How a client whose audit answers `audit` is judged by the cards read from its punches.
    let judged = async |audit: Value, cards: &[Value]| {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
        let app = Router::new().fallback(move || async move { Json(audit) });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let credentials = Credentials::parse(&json!({"sid":"abc123","token":"t0ken"})).unwrap();
        let source = Source {
            client: &Client::new(&origin, &credentials).unwrap(),
            station: 1,
            anchor: period.start().unwrap(),
            site: "",
        };
        let zone = clock::zone("America/Chicago").unwrap();
        let outcome = unrounded(&source, &zone, &period, cards).await;
        outcome.map_err(|error| error.code)
    };
    let audit = |active: Value| json!({"result":true,"data":{"active":active}});
    let made = |counted: &str| json!({"punchtime":"09:01 AM","effective":counted});
    let unreadable = || Err(codes::API_UNREADABLE.as_str().to_owned());
    let nothing = json!({"result":false,"data":"","errors":["No Content Found"]});
    for (answer, expected) in [
        (audit(json!([made("09:01 AM"), made("09:01 AM")])), Ok(())),
        (
            audit(json!([made("09:00 AM"), made("09:00 AM")])),
            Err(codes::PUNCHES_ROUNDED.as_str().to_owned()),
        ),
        (audit(json!([])), unreadable()),
        (nothing.clone(), unreadable()),
    ] {
        assert_eq!(judged(answer.clone(), &punched).await, expected, "{answer}");
    }
    assert_eq!(judged(nothing, &nobody).await, Ok(()));
}
