use super::*;
use axum::{
    Router,
    http::{Response, Uri},
};
use dispatch_core::collection::browser::http::FIXTURE;
use futures_util::stream;
use serde_json::json;

#[test]
fn an_answer_is_read_as_a_list_a_list_under_data_or_one_record_and_refused_when_it_failed() {
    let record = json!({"position": "Driver"});
    for (answer, expected) in [
        (json!([record.clone()]), vec![record.clone()]),
        (
            json!({"result": true, "data": [record.clone()]}),
            vec![record.clone()],
        ),
        (
            json!({"result": true, "data": record.clone()}),
            vec![record.clone()],
        ),
        (json!({"result": true, "data": null}), vec![]),
        // As it answers for someone with no punches, or when nobody is on leave.
        (
            json!({"result": false, "data": "", "errors": ["No Content Found"], "errorCount": 1,
                "records": 0}),
            vec![],
        ),
        (record.clone(), vec![record.clone()]),
    ] {
        assert_eq!(rows(&answer.to_string()).unwrap(), expected, "{answer}");
    }
    for answer in [
        json!({"result": false, "errors": ["no"]}).to_string(),
        json!({"result": false, "data": "", "errors": ["No Content Found", "no"]}).to_string(),
        json!({"result": false, "data": [record], "errors": ["No Content Found"]}).to_string(),
        json!({"data": "text"}).to_string(),
        "\"text\"".to_owned(),
        "<html>".to_owned(),
    ] {
        assert!(
            rows(&answer).unwrap_err().is(codes::API_UNREADABLE),
            "{answer}"
        );
    }
}

#[test]
fn a_throttled_request_waits_as_long_as_paycom_asks_and_is_given_up_when_that_is_too_long() {
    let throttled = |seconds: Option<u64>| WireError {
        refusal: Refusal::Unavailable,
        status: Some(429),
        retry_after: seconds.map(Duration::from_secs),
    };
    let failed = || WireError {
        status: Some(503),
        ..throttled(None)
    };
    assert_eq!(
        pause(&throttled(Some(17)), 4).unwrap(),
        Duration::from_secs(17)
    );
    assert_eq!(pause(&throttled(None), 1).unwrap(), PAUSE);
    assert_eq!(pause(&failed(), 1).unwrap(), PAUSE);
    // Asked too often, for a wait only a spent day would need, and failing twice.
    for (refused, tries) in [
        (throttled(Some(1)), 5),
        (throttled(Some(3600)), 1),
        (failed(), 2),
    ] {
        let error = pause(&refused, tries).unwrap_err();
        assert_eq!(error.code, "provider_unavailable");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_holds_back_the_requests_already_waiting_their_turn() {
    let start = Instant::now();
    let pace = Pace(Mutex::new(start));
    pace.turn().await;
    // Three wait for the next turns when Paycom throttles the first.
    let waiting = async {
        tokio::join!(pace.turn(), pace.turn(), pace.turn());
        start.elapsed()
    };
    let throttled = async {
        tokio::time::sleep(SPACING / 2).await;
        pace.hold(start + PAUSE).await;
    };
    let (elapsed, ()) = tokio::join!(waiting, throttled);
    assert!(elapsed >= PAUSE + 2 * SPACING, "{elapsed:?}");
    let first = async {
        pace.turn().await;
        start.elapsed()
    };
    assert!(first.await >= PAUSE + 3 * SPACING);
}

#[test]
fn api_credentials_are_an_sid_a_token_and_at_most_a_sunday_to_count_pay_periods_from() {
    let parsed =
        Credentials::parse(&json!({"sid":"abc123","token":"t0ken","periodStart":"2026-11-01"}))
            .unwrap();
    assert_eq!(
        (
            parsed.sid.as_str(),
            parsed.token.as_str(),
            parsed.period_start
        ),
        ("abc123", "t0ken", Date::new(2026, 11, 1).ok())
    );
    assert!(Credentials::parse(&json!({"sid":"abc123","token":"t0ken"})).is_ok());
    for refused in [
        // A Monday, a header's line break, a field of the sign-in's, and nothing at all.
        json!({"sid":"abc123","token":"t0ken","periodStart":"2026-11-02"}),
        json!({"sid":"abc\r\nX: y","token":"t0ken"}),
        json!({"sid":"abc123","token":"t0ken","password":"p"}),
        json!({"sid":"","token":"t0ken"}),
    ] {
        assert!(Credentials::parse(&refused).is_err(), "{refused}");
    }
}

#[test]
fn a_connection_is_ready_only_when_every_check_passed_and_fails_by_its_first_failure() {
    let mut checks = Checks::waiting();
    for id in CHECKS {
        checks.pass(id);
    }
    assert!(checks.outcome().is_ok());
    // Nobody on the roster leaves the employee functions unasked: not ready, and no failure.
    let mut unasked = Checks::waiting();
    for id in [CREDENTIALS, EMPLOYEE_DIRECTORY, CATEGORIES, PAY_PERIOD] {
        unasked.pass(id);
    }
    assert_eq!(unasked.outcome().unwrap_err().code, "roster_not_complete");
    checks.answered(PUNCH_HISTORY, &Answered::Off);
    checks.fail(PAY_PERIOD, codes::PERIOD_REQUIRED);
    assert!(checks.outcome().unwrap_err().is(codes::API_FUNCTION_OFF));
    let failed = checks
        .list()
        .into_iter()
        .filter(|check| check.state == CheckState::Failed)
        .map(|check| (check.id, check.error.unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(
        failed,
        [
            (
                PUNCH_HISTORY.to_owned(),
                "paycom_api_function_off".to_owned()
            ),
            (PAY_PERIOD.to_owned(), "paycom_period_required".to_owned()),
        ]
    );
}

#[test]
fn production_refuses_api_credentials_before_a_connection_is_touched_and_takes_a_sign_ins() {
    dispatch_core::testing::install(&[&crate::COLLECTOR], &[]);
    let (_root, mut store, dsp) = dispatch_core::testing::bootstrapped();
    let api = json!({"sid":"abc123","token":"t0ken"});
    let sign_in = json!({"clientCode":"TEST","username":"user","password":"synthetic-password",
        "securityAnswers":["one","two","three","four","five"]});
    for credentials in [&api, &sign_in] {
        assert!(
            store
                .accepts_credentials(&dsp, crate::PROVIDER, credentials)
                .is_ok()
        );
    }
    store.config.environment = dispatch_core::foundation::config::Environment::Production;
    let refused = store
        .accepts_credentials(&dsp, crate::PROVIDER, &api)
        .unwrap_err();
    assert!(refused.is(codes::API_UNAVAILABLE));
    assert!(
        store
            .accepts_credentials(&dsp, crate::PROVIDER, &sign_in)
            .is_ok()
    );
}

#[tokio::test]
async fn the_clients_own_data_center_is_told_by_the_answers_in_whatever_order_they_come() {
    let answer = |state: &'static str| match state {
        "own" => Ok((
            state,
            Answered::Rows(Page {
                rows: Vec::new(),
                partial: false,
                total: None,
            }),
        )),
        "off" => Ok((state, Answered::Off)),
        "missing" => Ok((state, Answered::Missing)),
        "refuses" => Ok((state, Answered::Refused)),
        _ => Err(Error::new("provider_unavailable", 502)),
    };
    for (one, another, expected) in [
        ("own", "refuses", Ok(Some("own"))),
        ("own", "off", Ok(Some("own"))),
        ("own", "missing", Ok(Some("own"))),
        ("own", "down", Ok(Some("own"))),
        ("off", "missing", Ok(Some("off"))),
        ("off", "down", Ok(Some("off"))),
        // Its own may be the one that failed: only when all refuse are the SID and Token wrong.
        ("down", "refuses", Err("provider_unavailable")),
        ("missing", "refuses", Err("paycom_api_unreadable")),
        ("refuses", "refuses", Ok(None)),
    ] {
        for order in [[one, another], [another, one]] {
            let found = driver::own(stream::iter(order.map(answer))).await;
            let found = found.map(|found| found.map(|(center, _)| center));
            let found = found.map_err(|error| error.code);
            assert_eq!(found, expected.map_err(str::to_owned), "{order:?}");
        }
    }
}

/// A stand-in for one data center: one that is `down`, `hangs` or `refuses` every client, or
/// the client's own, with every function `off` or where a connection finds all it asks for.
async fn center(state: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
    let app = Router::new().fallback(move |uri: Uri| async move {
        let status = match state {
            "down" => 503,
            "hangs" => std::future::pending().await,
            "refuses" => 401,
            "off" => 403,
            _ => 200,
        };
        let rows = match uri.path().trim_start_matches(ROOT) {
            "api/v1/employeedirectory" => json!([{"eecode":"A001"}]),
            "api/v1/cl/category" => json!([{"catcode":1,"catdesc":"Delivery Station Code"}]),
            _ => json!([]),
        };
        Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .header("retry-after", "0")
            .body(json!({"result":status == 200,"data":rows}).to_string())
            .unwrap()
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    origin
}

#[tokio::test]
async fn a_data_center_that_hangs_holds_up_no_connection_and_one_down_or_with_a_function_off_is_no_refusal()
 {
    let connected = async |states: [&'static str; 2]| {
        let mut centers = Vec::new();
        for state in states {
            centers.push(center(state).await);
        }
        let credentials = Credentials::parse(&json!({"sid":"abc123","token":"t0ken"})).unwrap();
        let anchor = Date::new(2026, 11, 1).ok();
        let mut driver = driver::Driver::new(credentials, String::new(), centers, anchor);
        // Less than one that hangs is given to answer.
        let connecting = tokio::time::timeout(Duration::from_secs(30), driver.connect());
        let outcome = connecting.await.expect("a data center in time");
        let taken = driver.asked().remove(0).state;
        (outcome.map_err(|error| error.code), taken)
    };
    assert_eq!(
        connected(["hangs", "own"]).await,
        (Ok(()), CheckState::Passed)
    );
    assert_eq!(
        connected(["down", "refuses"]).await,
        (Err("provider_unavailable".to_owned()), CheckState::Waiting)
    );
    assert_eq!(
        connected(["off", "refuses"]).await,
        (
            Err("paycom_api_function_off".to_owned()),
            CheckState::Passed
        )
    );
}
