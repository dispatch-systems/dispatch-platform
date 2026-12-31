//! When a live read opens the DSP's browser rather than reading natively: as the ladder answers
//! each read, its native reader failing or not.
use super::*;

/// A browser read the day and handed back a native reader.
fn browsed(ladder: &mut Ladder) {
    ladder.browsing();
    ladder.browsed();
}

#[tokio::test(start_paused = true)]
async fn cortex_unavailable_fails_every_read_for_ten_minutes_before_one_opens_the_browser() {
    let mut ladder = Ladder::default();
    // A whole read, natively or in the browser, starts them again.
    for whole in [browsed, Ladder::read_natively, browsed] {
        whole(&mut ladder);
        for _ in 0..20 {
            assert!(ladder.unavailable());
            tokio::time::advance(Duration::from_secs(30)).await;
        }
        assert!(!ladder.unavailable());
    }
    // Unavailable is no failure of the reader: the next read goes native.
    assert!(ladder.native_first());
}

#[test]
fn a_reader_failing_fresh_from_a_browser_leaves_the_next_reads_to_the_browser() {
    let mut ladder = Ladder::default();
    // One that read since it came fails: only that read opens the browser.
    browsed(&mut ladder);
    ladder.read_natively();
    ladder.failed();
    browsed(&mut ladder);
    assert!(ladder.native_first());
    // The one that browser handed back fails at once: that read opens the browser, as do the
    // next with no native read first, until native is tried again.
    ladder.failed();
    browsed(&mut ladder);
    let mut browser_reads = 0;
    while !ladder.native_first() {
        browsed(&mut ladder);
        browser_reads += 1;
    }
    assert_eq!(browser_reads, BROWSER_READS - 1);
    // And again, while a fresh one keeps failing.
    ladder.failed();
    browsed(&mut ladder);
    assert!(!ladder.native_first());
}

use dispatch_core::{
    State,
    collection::{
        api::types::ConnectionStatus,
        browser::http::{FIXTURE, SignedIn},
    },
    foundation::observability,
    testing,
};
use dispatch_routes::RoutesStore;
use serde_json::json;
use std::{future::Future, sync::Arc, task::Poll, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn authorized() -> dispatch_core::collection::browser::Pending<'static, ()> {
    Box::pin(async { Ok(()) })
}

fn request() -> Request {
    Request {
        collection: routes::Collection::Routes,
        mode: routes::Mode::Final,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: Some("area-1".into()),
        provider: Some("company-1".into()),
    }
}

pub(in crate::backend) fn response(status: u16, delay: Option<u64>, body: &str) -> String {
    let retry = delay
        .map(|d| format!("Retry-After: {d}\r\n"))
        .unwrap_or_default();
    format!(
        "HTTP/1.1 {status} Fixture\r\n{retry}Content-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A session signed in to a stand-in for Cortex that answers `responses` in turn, and it, ended
/// once each is sent.
async fn stand_in(responses: Vec<String>) -> (SignedIn, tokio::task::JoinHandle<()>) {
    stand_in_with(responses, |_| {}).await
}

async fn accept_request(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, String) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        headers.push(stream.read_u8().await.unwrap());
    }
    if let Some(len) = String::from_utf8_lossy(&headers).lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse::<usize>().ok())
            .flatten()
    }) && len > 0
    {
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).await.unwrap();
        if headers.starts_with(b"POST /operations/execution/api/transporters/locationUpdate ") {
            let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(payload["transporterIds"], json!(["driver-1", "driver-2"]));
            assert!(
                payload["serviceAreaId"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
            );
        }
    }
    (
        stream,
        String::from_utf8_lossy(&headers)
            .lines()
            .next()
            .unwrap()
            .to_owned(),
    )
}

pub(in crate::backend) async fn stand_in_with(
    responses: Vec<String>,
    mut before_reply: impl FnMut(&str) + Send + 'static,
) -> (SignedIn, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
    let server = tokio::spawn(async move {
        for response in responses {
            let (mut stream, request) = accept_request(&listener).await;
            before_reply(&request);
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let session = SignedIn {
        origin,
        cookies: Vec::new(),
        user_agent: "Fixture".into(),
    };
    (session, server)
}
async fn native(responses: Vec<String>) -> (Native, tokio::task::JoinHandle<()>) {
    let (session, server) = stand_in(responses).await;
    (Native::new(&session).unwrap(), server)
}
/// A DSP at a station whose routes are read live, its Cortex connected.
pub(in crate::backend) fn read_live() -> (tempfile::TempDir, Store, String, Arc<State>) {
    testing::install(
        &[&cortex::COLLECTOR],
        &[&dispatch_routes::FEATURE, &crate::FEATURE],
    );
    let (root, store, dsp) = testing::bootstrapped();
    let owner = testing::platform_owner(&store);
    store
        .set_profile(
            &dsp,
            json!({"stationCode":"TST1","abbreviation":"FXTR","setupRequired":false}),
        )
        .unwrap();
    for feature in ["routes", "live_route_data"] {
        store.set_feature(&dsp, feature, true, &owner).unwrap();
    }
    let credentials = json!({"username":"fixture@example.test","password":"fixture-password"});
    testing::connect(&store, &dsp, cortex::PROVIDER, &credentials).unwrap();
    let state = State::new(store.config.clone()).unwrap();
    (root, store, dsp, state)
}
/// Collects the day `request` names, in its scope, as the standard collection does: the scope
/// the reads after it are in.
async fn collect(state: &Arc<State>, store: &Store, dsp: &str, request: &Request) {
    let (day, mode) = (&request.date, request.mode);
    store
        .enqueue_routes(dsp, None, "before", Some(day), mode, 1)
        .unwrap();
    let read = serde_json::to_value(routes::fixture(request).unwrap()).unwrap();
    testing::run_job(state, dsp, read).await.unwrap();
}

#[tokio::test]
async fn throttling_and_cancelling_its_cooldown_keep_the_reader_until_its_connection_changes() {
    let (native, server) = native(
        [0, 0, 0, 20]
            .into_iter()
            .map(|delay| response(429, Some(delay), ""))
            .collect(),
    )
    .await;
    let request = request();
    let mut held = Held {
        native: Some(Handed {
            native,
            scope: routes::fixture(&request).unwrap().lists.scope,
            revision: 7,
        }),
        ..Held::default()
    };
    for _ in 0..4 {
        let result = held.read_native(&request, 7, &authorized).await;
        assert_eq!(
            result.err().map(|e| e.code).as_deref(),
            Some("cortex_throttled")
        );
        assert!(held.native.is_some());
        assert_eq!(held.ladder, Ladder::default());
    }
    server.await.unwrap();
    let mut pending = Box::pin(held.read_native(&request, 7, &authorized));
    std::future::poll_fn(|cx| {
        assert!(pending.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(pending);
    let counts: std::collections::HashMap<_, _> = held.map.traffic.take().into_iter().collect();
    // A wait cancelled before admission is not an HTTP request.
    assert_eq!(counts["native_requests"], 4);
    assert_eq!(counts["native_failures"], 4);
    assert_eq!(counts["native_throttled"], 4);
    assert!(held.native.is_some());
    assert!(
        held.read_native(&request, 8, &authorized)
            .await
            .unwrap()
            .is_err()
    );
    assert!(held.native.is_none());
}

#[tokio::test]
async fn a_stalled_itinerary_counts_as_a_provider_failure_before_the_map_deadline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let session = SignedIn {
        origin: format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port()),
        cookies: Vec::new(),
        user_agent: "Fixture".into(),
    };
    let mut reader = Native::new(&session).unwrap();
    let traffic = routes::Traffic::default();
    reader.measure_into(&traffic);
    let scope = routes::fixture(&request()).unwrap().lists.scope;
    let until = Instant::now() + Duration::from_secs(6);
    let read = tokio::time::timeout_at(
        until,
        reader.read_one(&scope, &authorized, "itinerary-1", "driver-1", until),
    );
    tokio::pin!(read);
    let stalled = async {
        let (mut page, _) = accept_request(&listener).await;
        let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
        page.write_all(response(200, None, key).as_bytes())
            .await
            .unwrap();
        accept_request(&listener).await
    };
    let _open = tokio::select! {
        stream = stalled => stream,
        _ = &mut read => panic!("itinerary never reached the provider"),
    };
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(7)).await;
    assert!(
        matches!(read.await, Ok(Err(Failure::Unavailable(err))) if err.is(Code::ProviderUnavailable))
    );
    let counts: std::collections::HashMap<_, _> = traffic.take().into_iter().collect();
    assert_eq!(counts["itinerary_requests"], 1);
    assert_eq!(counts["native_failures"], 1);
    assert_eq!(counts["native_interrupted"], 0);
}

#[tokio::test]
async fn task_errors_are_distinguished_from_a_failing_location_service() {
    let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
    let (mut reader, server) = native(vec![
        response(200, None, key),
        response(500, None, ""),
        response(503, None, ""),
    ])
    .await;
    let traffic = routes::Traffic::default();
    reader.measure_into(&traffic);
    let scope = routes::fixture(&request()).unwrap().lists.scope;
    let query = routes::TaskDetailQuery {
        tr_id: "ref-1".into(),
        task_type: "DROP_OFF".into(),
    };
    let until = Instant::now() + Duration::from_secs(10);
    assert!(matches!(
        reader
            .read_task_details(&scope, &authorized, "route-1", &[query], until)
            .await,
        Err(Failure::Unavailable(_))
    ));
    assert!(
        reader
            .read_locations(&scope, &authorized, &["driver-1".into(), "driver-2".into()])
            .await
            .is_err()
    );
    let counts: BTreeMap<_, _> = traffic.take().into_iter().collect();
    assert_eq!(counts["native_failures"], 2);
    assert_eq!(counts["task_http_500"], 1);
    assert_eq!(counts["task_other_5xx"], 0);
    server.await.unwrap();
}

#[tokio::test]
async fn a_gps_failure_and_recovery_are_counted_once_across_intervals() {
    let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
    let valid = r#"{"transportersLocation":[]}"#;
    let (mut reader, server) = native(vec![
        response(200, None, key),
        response(503, None, ""),
        response(200, None, valid).replace("text/html", "application/json"),
    ])
    .await;
    let traffic = routes::Traffic::default();
    reader.measure_into(&traffic);
    let scope = routes::fixture(&request()).unwrap().lists.scope;
    let ids = ["driver-1".to_owned(), "driver-2".to_owned()];
    assert!(
        reader
            .read_locations(&scope, &authorized, &ids)
            .await
            .is_err()
    );
    let first: std::collections::HashMap<_, _> = traffic.take().into_iter().collect();
    assert_eq!(first["native_failures"], 1);
    assert_eq!(first["native_recoveries"], 0);
    assert_eq!(first["gps_requests"], 1);
    reader
        .following()
        .read_locations(&scope, &authorized, &ids)
        .await
        .unwrap();
    let next: std::collections::HashMap<_, _> = traffic.take().into_iter().collect();
    assert_eq!(next["native_recoveries"], 1);
    assert_eq!(next["native_requests"], 1);
    assert_eq!(next["native_received_bytes"], valid.len() as u64);
    assert_eq!(next["native_failures"], 0);
    server.await.unwrap();
}

#[tokio::test]
async fn a_first_read_keeps_a_long_cooldown_and_releases_subsequent_turns_without_waiting() {
    let (native, server) = native(vec![response(429, Some(3600), "")]).await;
    let request = request();
    let scope = routes::fixture(&request).unwrap().lists.scope;
    let mut held = Held::default();
    held.ladder.browser_reads = 3;
    let first = held
        .read_fresh(native, scope, 7, &request, &authorized)
        .await;
    assert_eq!(
        first.err().map(|e| e.code).as_deref(),
        Some("cortex_throttled")
    );
    server.await.unwrap();
    assert!(held.native.as_ref().unwrap().native.has_cooldown());
    let mut next = Box::pin(held.read_native(&request, 7, &authorized));
    std::future::poll_fn(|cx| {
        // No timer or provider request may occupy the shared turn during a long cooldown.
        let Poll::Ready(Err(error)) = next.as_mut().poll(cx) else {
            panic!("long cooldown held the turn or lost its reader")
        };
        assert_eq!(error.code, "cortex_throttled");
        Poll::Ready(())
    })
    .await;
    drop(next);
    assert!(held.native.is_some());
}

#[tokio::test]
async fn cancelling_a_first_native_read_retains_its_cooldown_before_the_browser_handoff() {
    let page = r#"<title>DSP Console</title>{"hmacSession":{"sessionKey":"fixture-key","sessionId":"fixture-session"}}"#;
    let (native, server) =
        native(vec![response(200, None, page), response(429, Some(20), "")]).await;
    let request = request();
    let scope = routes::fixture(&request).unwrap().lists.scope;
    let mut held = Held::default();
    held.ladder.browser_reads = 3;
    let mut reading = Box::pin(held.read_fresh(native, scope, 7, &request, &authorized));
    // Cancel after the first throttle was observed, while the first native read awaits
    // its retry. Polls are driven by the provider future's own wakeups.
    std::future::poll_fn(|cx| {
        let (result, events) = observability::recorded(|| reading.as_mut().poll(cx));
        assert!(result.is_pending());
        if events
            .iter()
            .any(|e| e["event"] == "cortex.routes_read_failed" && e["fields"]["status"] == 429)
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    drop(reading);
    server.await.unwrap();
    assert!(held.native.as_ref().unwrap().native.has_cooldown());
    let mut next = Box::pin(held.read_native(&request, 7, &authorized));
    std::future::poll_fn(|cx| {
        // The browser ladder cannot discard a newly handed reader's outstanding cooldown.
        assert!(next.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(next);
    assert!(held.native.is_some());
    assert!(
        held.read_native(&request, 8, &authorized)
            .await
            .unwrap()
            .is_err()
    );
    assert!(held.native.is_none());
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test]
async fn changing_connection_or_route_scope_during_a_cooldown_stops_its_retry() {
    for (change, code) in [
        ("credentials", "connection_changed"),
        ("owner", "connection_changed"),
        ("published_scope", "routes_scope_mismatch"),
    ] {
        let (_root, store, dsp, state) = read_live();
        let revision = store
            .connection_revision(&dsp, cortex::PROVIDER)
            .unwrap()
            .unwrap();
        let request = dispatch_routes::live_request(&store, &dsp).unwrap();
        let scope = routes::fixture(&request).unwrap().lists.scope;
        let check = authorize(&state, &dsp, &request, revision);
        let page = r#"<title>DSP Console</title>{"hmacSession":{"sessionKey":"fixture-key","sessionId":"fixture-session"}}"#;
        let (native, server) =
            native(vec![response(200, None, page), response(429, Some(20), "")]).await;
        let mut held = Held::default();
        let mut reading = Box::pin(held.read_fresh(native, scope, revision, &request, &check));
        std::future::poll_fn(|cx| {
            let (result, events) = observability::recorded(|| reading.as_mut().poll(cx));
            assert!(result.is_pending());
            if events
                .iter()
                .any(|e| e["event"] == "cortex.routes_read_failed" && e["fields"]["status"] == 429)
            {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        server.await.unwrap();
        tokio::time::pause();
        if change == "credentials" {
            testing::connect(
                &store,
                &dsp,
                cortex::PROVIDER,
                &json!({"username":"replacement@example.test","password":"replacement-password"}),
            )
            .unwrap();
            testing::change_connection(&store, &dsp, cortex::PROVIDER).unwrap();
        } else if change == "owner" {
            // A job is asked for a person meanwhile.
            state.left_to_owner(&dsp, cortex::PROVIDER, revision).await;
        } else {
            // Another collection publishes a newly resolved scope while this native reader
            // still holds the one discovery resolved before its cooldown.
            let mut published = request.clone();
            published.service_area_id = Some("new-area".into());
            published.provider = Some("new-provider".into());
            collect(&state, &store, &dsp, &published).await;
        }
        tokio::time::advance(Duration::from_secs(20)).await;
        let result = reading.await;
        assert_eq!(
            result.err().map(|e| e.code).as_deref(),
            Some(code),
            "{change}"
        );
        assert!(held.native.is_none());
        tokio::time::resume();
    }
}

/// Has the DSP's routes read every thirty seconds.
fn read_often(store: &Store, dsp: &str) {
    let (owner, often) = (testing::a_user(store), json!({"every":"0.5"}));
    let section = &settings::COLLECTION;
    dispatch_core::settings::save(store, dsp, &owner, section, &often, 0, false).unwrap();
}
/// How far apart the DSP's reads are now, in seconds.
fn apart(store: &Store, dsp: &str) -> u64 {
    let schedule = READER.schedule(store, dsp).unwrap().unwrap();
    schedule.apart().as_secs()
}
/// Whether the server was woken since it was last asked, to plan every DSP's reads again.
async fn woken(state: &State) -> bool {
    let woken = state.readers_wake.notified();
    tokio::time::timeout(Duration::ZERO, woken).await.is_ok()
}

#[test]
fn dev_with_maps_enabled_skips_live_cortex_reads_and_keeps_the_saved_schedule() {
    use dispatch_core::foundation::config::Environment;

    let (_root, mut store, dsp, _) = read_live();
    let owner = testing::platform_owner(&store);
    store.set_feature(&dsp, map::SWITCH, true, &owner).unwrap();
    read_often(&store, &dsp);
    assert_eq!(apart(&store, &dsp), 30);

    store.config.development = false;
    store.config.fixture = false;
    assert!(READER.schedule(&store, &dsp).unwrap().is_none());

    store.config.environment = Environment::Production;
    assert_eq!(apart(&store, &dsp), 30);
}

// From the DSP's first read on, with no day kept to name its account.
#[tokio::test]
async fn a_dsps_reads_are_spaced_while_cortex_throttles_its_account() {
    let (_root, mut store, dsp, state) = read_live();
    read_often(&store, &dsp);
    let (session, server) = stand_in(vec![response(429, Some(3600), "")]).await;
    store.config.fixture_url = Some(session.origin.clone());
    assert_eq!(apart(&store, &dsp), 30);

    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let revision = store.connection_revision(&dsp, cortex::PROVIDER);
    let mut held = Held {
        native: Some(Handed {
            native: Native::new(&session).unwrap(),
            scope: routes::fixture(&request).unwrap().lists.scope,
            revision: revision.unwrap().unwrap(),
        }),
        ..Held::default()
    };
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let read = READER.read(&reading, &mut held).await;
    assert_eq!(read.err().unwrap().code, "cortex_throttled");
    server.await.unwrap();
    assert_eq!(apart(&store, &dsp), 60);
}

// Each opens one more, which a DSP that chose thirty seconds would every thirty seconds.
#[tokio::test]
async fn reads_that_keep_opening_the_browser_are_spaced_until_one_goes_natively() {
    let (_root, mut store, dsp, state) = read_live();
    read_often(&store, &dsp);
    let (session, _cortex) = stand_in(Vec::new()).await;
    store.config.fixture_url = Some(session.origin.clone());
    // With no day collected to name its scope, each of its reads needs the browser.
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let mut held = Held::default();
    // While it's open elsewhere, as for a member, none opens.
    let elsewhere = reading.browser(cortex::PROVIDER).await.unwrap();
    for _ in 0..2 {
        let read = READER.read(&reading, &mut held).await;
        assert_eq!(read.err().unwrap().code, "connection_busy");
    }
    elsewhere.close().await;
    // The first can't sign in. The server plans the reads after the second at once.
    for (password, signs_in, spaced, planned) in [
        ("require-verification", false, 30, false),
        ("fixture-password", true, 300, true),
        ("fixture-password", true, 300, false),
    ] {
        let credentials = json!({"username":"fixture@example.test","password":password});
        testing::connect(&store, &dsp, cortex::PROVIDER, &credentials).unwrap();
        let read = READER.read(&reading, &mut held).await;
        assert_eq!(read.is_ok_and(|read| read.browser), signs_in);
        assert_eq!(apart(&store, &dsp), spaced);
        assert_eq!(woken(&state).await, planned);
    }
    // In fixture mode none runs.
    store.config.fixture_url = None;
    assert_eq!(apart(&store, &dsp), 30);
    store.config.fixture_url = Some(session.origin.clone());

    held.native = Some(Handed {
        native: Native::new(&session).unwrap(),
        scope: routes::fixture(&request()).unwrap().lists.scope,
        revision: 7,
    });
    held.ladder.read_natively();
    READER.note(&reading, &held);
    assert_eq!(apart(&store, &dsp), 30);
    assert!(woken(&state).await);
}

// A job is asked for a person while the live reader holds a session of its own.
#[tokio::test]
async fn a_connection_left_to_its_owner_is_not_read_with_the_session_a_reader_holds() {
    let (_root, store, dsp, state) = read_live();
    let revision = store.connection_revision(&dsp, cortex::PROVIDER);
    let revision = revision.unwrap().unwrap();
    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let (native, _cortex) = native(vec![response(200, None, "")]).await;
    let mut held = Held {
        native: Some(Handed {
            native,
            scope: routes::fixture(&request).unwrap().lists.scope,
            revision,
        }),
        ..Held::default()
    };
    let reads = || READER.schedule(&store, &dsp).unwrap().is_some();
    assert!(reads());
    state.left_to_owner(&dsp, cortex::PROVIDER, revision).await;
    assert!(!reads());
    // Told at once, the server stops the reader, which loses the session it held.
    assert!(woken(&state).await);
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let read = READER.read(&reading, &mut held).await;
    assert_eq!(
        read.err().map(|error| error.code).as_deref(),
        Some("connection_required")
    );
    // The owner signs in.
    testing::ready_connection(&store, &dsp, cortex::PROVIDER).unwrap();
    assert!(reads());
}

#[tokio::test]
async fn a_read_asked_for_a_person_opens_no_browser_and_leaves_its_connection_to_the_owner() {
    let (_root, store, dsp, state) = read_live();
    // A day read before names the scope, so this read starts from the saved session.
    let today = dispatch_routes::live_request(&store, &dsp).unwrap();
    collect(&state, &store, &dsp, &today).await;
    let (session, server) = stand_in(vec![response(428, None, "")]).await;
    testing::save_session(&store, &dsp, cortex::PROVIDER, &session).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let mut held = Held::default();
    let read = READER.read(&reading, &mut held).await;
    let why = Some("captcha_required");
    assert_eq!(read.err().map(|error| error.code).as_deref(), why);
    server.await.unwrap();
    let connection = store.connection_for(&dsp, cortex::PROVIDER).unwrap();
    assert_eq!(
        (connection.status, connection.error.as_deref()),
        (ConnectionStatus::Error, why)
    );
    // The next read asks Cortex with neither.
    assert!(held.native.is_none());
    let saved = reading.saved_session(cortex::PROVIDER).await.unwrap();
    assert!(saved.is_none());
}

// The two list requests run concurrently, so both responses include both arrays.
// The stand-in can publish a new list after a selected route is requested, before
// its answer arrives. No timing assumptions about either the gate or the server.
#[tokio::test]
async fn the_map_shares_one_opened_route_from_the_kept_lists_and_stops_at_a_challenge() {
    use dispatch_core::{
        accounts::{SessionLifetime, SignIn},
        foundation::{clock, config::Site},
        server::http::route::Dsp,
    };
    let (_root, mut store, dsp, _) = read_live();
    let owner = testing::platform_owner(&store);
    store.set_feature(&dsp, map::SWITCH, true, &owner).unwrap();
    let hour = clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now()).hour();
    let zone = format!("Etc/GMT{:+}", i32::from(hour) - 11);
    testing::set_dsp(&store, &dsp, "Fixture Logistics", &zone).unwrap();
    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let capture = routes::fixture(&request).unwrap();
    let mut list = capture.lists.summaries;
    list["rmsRouteSummaries"] = capture.lists.route_summaries["rmsRouteSummaries"].clone();
    list["transporters"][0]["lastLocation"] = json!({"latitude":42.0,"longitude":-122.25});
    list["itinerarySummaries"][0]["routes"] = json!([{"routeId":"1000","routeCode":"CX101"}]);
    list["itinerarySummaries"][0]["plannedCompletedStops"] = json!(1);
    list["rmsRouteSummaries"][0]["routeStatus"] = json!("DEPARTED");
    list["rmsRouteSummaries"][0]["progressStatus"] = json!("AT_RISK");
    list["rmsRouteSummaries"][0]["routeDeliveryProgress"] =
        json!({"completedStops":2,"plannedCompletedStops":3,"totalStops":5});
    list["itinerarySummaries"][0]["totalPackages"] = json!(12);
    list["itinerarySummaries"][0]["packageSummary"] = json!({
        "REMAINING":4,"DELIVERED":3,"UNDELIVERABLE":1,"PICKUP_FAILED":2,"REATTEMPTABLE":1,
        "MISSING":1,"RETURNED":1
    });
    list["itinerarySummaries"][1]["companyId"] = json!("another");
    list["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "companyId":capture.lists.scope.provider, "transporterId":"other",
            "itineraryId":"another-itinerary", "stopProgress":{"completed":4}
        }));
    list["transporters"].as_array_mut().unwrap().push(json!({
        "transporterId":"other", "lastLocation":{"latitude":42,"longitude":181}
    }));
    let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
    let json_response =
        |body: &str| response(200, None, body).replace("text/html", "application/json");
    let lists = json_response(&list.to_string());
    let mut wrong: serde_json::Value =
        serde_json::from_str(&capture.itineraries[0].detail.text().unwrap()).unwrap();
    wrong["itineraryDetails"]["companyId"] = json!("another");
    let mut detail: serde_json::Value =
        serde_json::from_str(&capture.itineraries[0].detail.text().unwrap()).unwrap();
    let stops = detail["itineraryDetails"]["stops"].as_array_mut().unwrap();
    // An explicit customer pickup remains visible even when it comes first.
    stops[0]["dispatchStopFlag"] = json!(false);
    let mut reassigned = stops[1].clone();
    reassigned["stopId"] = json!("taken-over");
    reassigned["sequenceNumber"] = json!(3);
    for (i, task) in reassigned["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        task["transporterId"] = json!("other");
        task["taskId"] = json!(format!("other-{i}"));
    }
    stops.push(reassigned);
    let answer = json_response(&detail.to_string());
    let (replace, mut replacements) = tokio::sync::mpsc::unbounded_channel::<map::Publication>();
    let target = dsp.clone();
    let (session, server) = stand_in_with(
        vec![
            response(200, None, key),
            lists.clone(),
            lists,
            json_response(&wrong.to_string()),
            answer.clone(), // The assignment changes during this read.
            answer.clone(), // A routine list refresh during this read.
            answer,         // The two callers share the retry on the new roster.
            response(428, None, ""),
        ],
        move |_| {
            if let Ok(next) = replacements.try_recv() {
                next.publish(&target);
            }
        },
    )
    .await;
    store.config.fixture_url = Some(session.origin.clone());
    let state = State::new(store.config.clone()).unwrap();
    let raw = state
        .login(
            SignIn {
                email: "owner@example.test".into(),
                password: "test-password-long".into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap()
        .session;
    let access = Dsp("live_route_data.view");
    let auth = store.authenticate(&raw, &Site::Admin).unwrap();
    let member = store.context(&auth, &dsp, access.0).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let revision = store
        .readable_revision(&dsp, cortex::PROVIDER)
        .unwrap()
        .unwrap();
    let mut held = Held {
        native: Some(Handed {
            native: Native::new(&session).unwrap(),
            scope: capture.lists.scope,
            revision,
        }),
        ..Held::default()
    };
    let roster = || map::routes(&store, &state, &member, None).unwrap().0;
    let read = READER.read(&reading, &mut held).await.unwrap();
    assert!(roster().drivers.is_empty());
    let next = |offset, reassigned| {
        let mut lists = read.lists.clone();
        lists.finished_at += offset;
        if reassigned {
            lists.summaries["itinerarySummaries"][0]["transporterId"] = json!("replacement");
        }
        map::Publication::prepare(
            &reading,
            &held.map,
            &lists,
            revision,
            request.clone(),
            held.native.as_ref().map(|h| &h.native),
        )
    };
    let (changed, restored, refreshed) = (next(1, true), next(2, false), next(3, false));
    READER.kept(&reading, read).await.unwrap();
    let routes = roster();
    assert!(!routes.fixture);
    assert_eq!(routes.drivers.len(), 2);
    let first = &routes.drivers[0];
    assert_eq!(first.position.as_ref().unwrap().longitude, -122.25);
    assert_eq!(first.primary.delta, Some(-1));
    assert_eq!(first.primary.pace.as_deref(), Some("AT_RISK"));
    assert_eq!((first.remaining, first.issues), (4, 6));
    assert!(routes.drivers[1].position.is_none());
    let open = |id: &str| map::detail(&state, access, member.clone(), id.to_owned(), None, None);
    assert_eq!(open("itinerary-2").await.err().unwrap().status, 404);
    // Even matching IDs do not admit an explicitly foreign response.
    assert_eq!(
        open(&first.id).await.err().unwrap().code,
        "live_routes_unavailable"
    );
    replace.send(changed).unwrap();
    assert_eq!(open(&first.id).await.err().unwrap().status, 404);
    restored.publish(&dsp);
    let back = roster();
    assert_ne!(first.assignment_at, back.drivers[0].assignment_at);
    replace.send(refreshed).unwrap();
    let (one, two) = tokio::join!(open(&first.id), open(&first.id));
    let (one, two) = (one.unwrap(), two.unwrap());
    assert!(Arc::ptr_eq(&one, &two));
    assert_eq!(one.stops.len(), 2); // No empty stop for the other driver's tasks.
    assert_eq!(one.stops[0].packages[0].status, "picked_up");
    assert!(one.stops[0].position.is_none()); // A pickup has a scan but no address pin.
    assert_eq!(one.stops[1].position.as_ref().unwrap().latitude, 34.01);
    assert!(one.stops[1].expected_at.is_some());
    let challenge = open("another-itinerary").await.err().unwrap();
    assert!(challenge.is(Code::CaptchaRequired));
    server.await.unwrap();
    assert!(roster().drivers.is_empty());
    assert_eq!(open(&first.id).await.err().unwrap().status, 404);
    assert!(
        store
            .readable_revision(&dsp, cortex::PROVIDER)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn the_map_caches_multiple_opened_routes_within_a_poll_and_clears_them_on_refresh() {
    use dispatch_core::{
        accounts::{SessionLifetime, SignIn},
        foundation::{clock, config::Site},
        server::http::route::Dsp,
    };
    let (_root, mut store, dsp, _) = read_live();
    let owner = testing::platform_owner(&store);
    store.set_feature(&dsp, map::SWITCH, true, &owner).unwrap();
    let hour = clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now()).hour();
    let zone = format!("Etc/GMT{:+}", i32::from(hour) - 11);
    testing::set_dsp(&store, &dsp, "Fixture Logistics", &zone).unwrap();
    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let capture = routes::fixture(&request).unwrap();
    let mut list = capture.lists.summaries;
    list["rmsRouteSummaries"] = capture.lists.route_summaries["rmsRouteSummaries"].clone();
    let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
    let json_response =
        |body: &str| response(200, None, body).replace("text/html", "application/json");
    let lists = json_response(&list.to_string());
    let first_body = json_response(&capture.itineraries[0].detail.text().unwrap());
    let second_body = json_response(&capture.itineraries[1].detail.text().unwrap());
    // Two viewers share one location request, without evicting either itinerary.
    let sample = dispatch_core::db::now() - 10_000;
    let batch = json_response(&json!({"transportersLocation":[
        {"transporterId":"driver-1", "epochTimestamp":sample, "geocode":{"latitude":42.0,"longitude":-122.25}},
        {"transporterId":"driver-2", "epochTimestamp":sample, "geocode":{"latitude":-99.0,"longitude":10.0}},
        {"transporterId":"foreign","epochTimestamp":sample,"geocode":{"latitude":12.0,"longitude":34.0}}
    ]}).to_string());
    let (sent, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let (session, server) = stand_in_with(
        vec![
            response(200, None, key),
            lists.clone(),
            lists,
            first_body.clone(),
            second_body.clone(),
            batch,
            first_body.clone(),
            response(503, None, ""),
            second_body,
            first_body,
        ],
        move |req| {
            sent.send((req.to_owned(), tokio::time::Instant::now()))
                .unwrap()
        },
    )
    .await;
    store.config.fixture_url = Some(session.origin.clone());
    let state = State::new(store.config.clone()).unwrap();
    let raw = state
        .login(
            SignIn {
                email: "owner@example.test".into(),
                password: "test-password-long".into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap()
        .session;
    let access = Dsp("live_route_data.view");
    let auth = store.authenticate(&raw, &Site::Admin).unwrap();
    let member = store.context(&auth, &dsp, access.0).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let revision = store
        .readable_revision(&dsp, cortex::PROVIDER)
        .unwrap()
        .unwrap();
    let mut held = Held {
        native: Some(Handed {
            native: Native::new(&session).unwrap(),
            scope: capture.lists.scope,
            revision,
        }),
        ..Held::default()
    };
    let read = READER.read(&reading, &mut held).await.unwrap();
    let mut next_lists = read.lists.clone();
    next_lists.finished_at += 1;
    let refreshed = map::Publication::prepare(
        &reading,
        &held.map,
        &next_lists,
        revision,
        request,
        held.native.as_ref().map(|h| &h.native),
    );
    let first: std::collections::HashMap<_, _> = READER
        .kept(&reading, read)
        .await
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(first["native_requests"], 3); // page key and both lists
    assert_eq!(first["gps_requests"], 0);
    assert_eq!(first["gps_missing"], 2);
    let routes = map::routes(&store, &state, &member, None).unwrap().0;
    assert_eq!(routes.drivers.len(), 2);
    let first_id = routes.drivers[0].id.clone();
    let second_id = routes.drivers[1].id.clone();
    let open = |id: &str| map::detail(&state, access, member.clone(), id.to_owned(), None, None);
    let a1 = open(&first_id).await.unwrap();
    let b1 = open(&second_id).await.unwrap();
    assert!(
        a1.stops
            .iter()
            .flat_map(|s| &s.packages)
            .any(|p| p.position.is_some()),
        "executed packages project their Cortex executionGeocode onto LiveParcel.position"
    );
    let updates = || map::gps::updates(&state, member.clone(), access, routes.cursor.clone());
    let (one, two) = tokio::join!(updates(), updates());
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_eq!(one.cursor, two.cursor);
    assert!(one.fleet.is_none());
    assert_eq!(one.positions.len(), 2);
    assert_eq!(one.positions[0].position_at, Some(sample));
    assert_eq!(
        one.positions[0].position.as_ref().unwrap().longitude,
        -122.25
    );
    assert!(one.positions[1].position.is_none());
    // Switching back to the first driver hits the per-roster cache without another Cortex read.
    let a2 = open(&first_id).await.unwrap();
    assert!(Arc::ptr_eq(&a1, &a2));
    assert_ne!(a1.id, b1.id);
    let before = map::overview::read(&store, &state, &member, "all", None, false).unwrap();
    // A new poll clears cached routes so the next open reads fresh stops.
    let counts: std::collections::HashMap<_, _> = refreshed.publish(&dsp).into_iter().collect();
    // The full detail cache expires, but neither route should vanish from All stops.
    let fleet = map::overview::read(&store, &state, &member, "all", None, false).unwrap();
    assert_eq!(fleet.loaded, 2);
    assert_eq!(fleet.cursor, before.cursor);
    assert_ne!(fleet.updated_at, before.updated_at);
    assert_eq!(
        fleet.left + fleet.completed + fleet.issues,
        a1.stops.len() + b1.stops.len()
    );
    assert_eq!(counts["gps_located"], 1);
    assert_eq!(counts["gps_missing"], 1);
    assert!(counts["gps_oldest_ms"] >= 10_000);
    let traffic: std::collections::HashMap<_, _> = held.map.traffic.take().into_iter().collect();
    assert_eq!(traffic["native_requests"], 3);
    assert_eq!(traffic["gps_requests"], 1);
    assert_eq!(traffic["itinerary_requests"], 2);
    assert!(traffic["native_received_bytes"] > 0 && traffic["native_sent_bytes"] > 0);
    assert!(held.map.traffic.take().is_empty());
    let new_roster = map::gps::updates(&state, member.clone(), access, one.cursor)
        .await
        .unwrap();
    let fresh = new_roster.fleet.unwrap();
    assert!(routes.map_scope.is_some());
    assert_eq!(routes.map_scope, fresh.map_scope);
    assert_eq!(fresh.drivers[0].position_at, Some(sample));
    assert_eq!(
        fresh.drivers[0].assignment_at,
        routes.drivers[0].assignment_at
    );
    let a3 = open(&first_id).await.unwrap();
    assert!(!Arc::ptr_eq(&a1, &a3));
    let patch = map::updates::patch(&dsp, &a1.cursor, &a3).unwrap();
    assert!(patch.changes.is_empty() && patch.estimates.is_empty());
    assert_eq!(patch.cursor, a3.cursor);
    assert!(map::updates::patch(&dsp, &b1.cursor, &a3).is_none());
    let (one, two) = tokio::join!(open(&second_id), open(&second_id));
    assert_eq!(one.err().unwrap().status, 503);
    assert_eq!(two.err().unwrap().status, 503);
    let traffic: std::collections::HashMap<_, _> = held.map.traffic.take().into_iter().collect();
    assert_eq!(traffic["itinerary_requests"], 2); // one fresh read, one shared failure
    assert_eq!(traffic["native_failures"], 1);

    // Both loads changed. All stops and Issues should share the same two
    // native reads, including finished routes with no tote work left.
    next_lists.finished_at += 1;
    for row in next_lists.summaries["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
    {
        row["totalPackages"] = json!(3);
    }
    map::Publication::prepare(
        &reading,
        &held.map,
        &next_lists,
        revision,
        dispatch_routes::live_request(&store, &dsp).unwrap(),
        held.native.as_ref().map(|h| &h.native),
    )
    .publish(&dsp);
    let view =
        |name, since| map::overview::read(&store, &state, &member, name, since, true).unwrap();
    while requests.try_recv().is_ok() {}
    let counts = view("drivers", None);
    assert!(!counts.refreshing && counts.loaded == 0);
    let issues = view("issues", None);
    assert!(issues.refreshing);
    let all = view("all", Some(&fleet.cursor));
    assert_ne!(all.cursor, fleet.cursor);
    assert!(all.base.is_none() && all.routes.unwrap().is_empty());
    assert_eq!(all.loaded, 0);
    // Serving the last request proves the first response was already committed.
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    let progress = view("issues", Some(&issues.cursor));
    assert_eq!(progress.base, Some(issues.cursor));
    assert_eq!(progress.package_issues, 1);
    let delta = progress.routes.unwrap();
    assert!(
        delta
            .iter()
            .any(|r| r.id == second_id && r.stops.len() == 1)
    );
    // Count at the provider. The last reply can still be in flight here.
    let (first, start) = requests.try_recv().unwrap();
    let (second, next) = requests.try_recv().unwrap();
    assert!(first.contains("itineraryId=itinerary-2"));
    assert!(second.contains("itineraryId=itinerary-1"));
    assert!(
        next - start >= Duration::from_millis(500),
        "fleet reads too close together"
    );
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn stop_details_caches_tr_details_and_preserves_tote_after_delivery() {
    stop_details_with_partial_reply(StopReply::Omitted).await;
}

#[tokio::test]
async fn a_failed_delivery_lookup_still_returns_the_pickup_details_at_the_same_stop() {
    stop_details_with_partial_reply(StopReply::FailedDelivery).await;
}

#[tokio::test]
async fn a_malformed_delivery_reply_does_not_hide_the_pickup() {
    stop_details_with_partial_reply(StopReply::MalformedDelivery).await;
}

#[tokio::test]
async fn a_failed_delivery_and_omitted_pickup_wait_for_both_to_be_retryable() {
    stop_details_with_partial_reply(StopReply::EmptyPickup).await;
}

enum StopReply {
    Omitted,
    FailedDelivery,
    MalformedDelivery,
    EmptyPickup,
}

async fn stop_details_with_partial_reply(reply: StopReply) {
    use dispatch_core::{
        accounts::{SessionLifetime, SignIn},
        foundation::{clock, config::Site},
        server::http::route::Dsp,
    };

    let (_root, mut store, dsp, _state) = read_live();
    let owner = testing::platform_owner(&store);
    store.set_feature(&dsp, map::SWITCH, true, &owner).unwrap();
    let hour = clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now()).hour();
    let zone = format!("Etc/GMT{:+}", i32::from(hour) - 11);
    testing::set_dsp(&store, &dsp, "Fixture Logistics", &zone).unwrap();
    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let mut capture = routes::fixture(&request).unwrap();
    let now = dispatch_core::db::now();
    capture.lists.started_at = now;
    capture.lists.finished_at = now;
    let mut list = capture.lists.summaries.clone();
    list["rmsRouteSummaries"] = capture.lists.route_summaries["rmsRouteSummaries"].clone();

    list["itinerarySummaries"][0]["latestTaskExecutionTime"] = json!(now);
    // Inject rmsRouteId, driverAssistText, DOG_RISK_LEVEL, and a non-delivered task for stop 1.
    let mut first_json: serde_json::Value =
        serde_json::from_str(&capture.itineraries[0].detail.text().unwrap()).unwrap();
    first_json["itineraryDetails"]["rmsRouteId"] = json!("18308530-64");
    first_json["itineraryDetails"]["stops"][0]["dispatchStopFlag"] = json!(false);
    let tr_id = first_json["itineraryDetails"]["stops"][0]["tasks"][0]["domainMap"]["trId"]
        .as_str()
        .unwrap()
        .to_owned();
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["driverAssistText"] = json!("606");
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["domainMap"]["DOG_RISK_LEVEL"] =
        json!("HIGH");
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["taskState"] = json!("YOU_ARE_NEXT");
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["executionStatus"] = json!("PENDING");
    let fail_delivery = !matches!(reply, StopReply::Omitted);
    if fail_delivery {
        // The delivery is requested separately and sorts before the pickup.
        first_json["itineraryDetails"]["stops"][0]["tasks"][1]["taskType"] = json!("DROP_OFF");
    }
    let before_delivery = first_json.to_string();

    // After delivery, Cortex clears bagName/containerName and marks task DELIVERED.
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["taskState"] = json!("DELIVERED");
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["taskStateContext"] =
        json!("DELIVERED_TO_DOORSTEP");
    first_json["itineraryDetails"]["stops"][0]["tasks"][0]["executionStatus"] = json!("COMPLETE");
    // The same summary also hides an issue and a revised ETA at the next stop.
    let second = &mut first_json["itineraryDetails"]["stops"][1];
    second["tasks"][1]["taskState"] = json!("DAMAGED");
    second["expectedStartTime"] = json!(now + 60_000);
    let after_delivery = first_json.to_string();

    let tr_details_body = json!({
        "trDetails": [{
            "trId": tr_id,
            "bagName": "Yellow 427",
            "instructions": "Leave behind porch pillar",
            "packageNotes": [{ "packageNoteType": "SAFE_DELIVERY_LOCATION", "noteContent": ["Front door receive"] }],
            "addressAccessibility": { "accessCode": ["#4482"], "deliveryHint": null }
        }]
    })
    .to_string();

    let key = r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#;
    let json_response =
        |body: &str| response(200, None, body).replace("text/html", "application/json");
    let lists = json_response(&list.to_string());
    let mut replies = vec![
        response(200, None, key),
        lists.clone(),
        lists,
        json_response(&before_delivery),
    ];
    if fail_delivery {
        replies.push(if matches!(reply, StopReply::MalformedDelivery) {
            json_response("{}")
        } else {
            response(500, None, "")
        });
    }
    replies.push(if matches!(reply, StopReply::EmptyPickup) {
        json_response(r#"{"trDetails":[]}"#)
    } else {
        json_response(&tr_details_body)
    });
    if !fail_delivery {
        replies.push(json_response(&after_delivery));
    }
    let (session, server) = stand_in(replies).await;
    store.config.fixture_url = Some(session.origin.clone());
    let state = State::new(store.config.clone()).unwrap();
    let raw = state
        .login(
            SignIn {
                email: "owner@example.test".into(),
                password: "test-password-long".into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap()
        .session;
    let access = Dsp("live_route_data.view");
    let auth = store.authenticate(&raw, &Site::Admin).unwrap();
    let member = store.context(&auth, &dsp, access.0).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let revision = store
        .readable_revision(&dsp, cortex::PROVIDER)
        .unwrap()
        .unwrap();
    let mut held = Held {
        native: Some(Handed {
            native: Native::new(&session).unwrap(),
            scope: capture.lists.scope,
            revision,
        }),
        ..Held::default()
    };
    let read = READER.read(&reading, &mut held).await.unwrap();
    let mut next_lists = read.lists.clone();
    next_lists.finished_at += 1;
    let refreshed = map::Publication::prepare(
        &reading,
        &held.map,
        &next_lists,
        revision,
        request.clone(),
        held.native.as_ref().map(|h| &h.native),
    );
    next_lists.finished_at += 1;
    let refreshed_counts = map::Publication::prepare(
        &reading,
        &held.map,
        &next_lists,
        revision,
        request,
        held.native.as_ref().map(|h| &h.native),
    );
    READER.kept(&reading, read).await.unwrap();
    let routes = map::routes(&store, &state, &member, None).unwrap().0;
    let route_id = routes.drivers[0].id.clone();
    let opened = map::detail(&state, access, member.clone(), route_id.clone(), None, None)
        .await
        .unwrap();
    let unhydrated = opened.cursor.clone();
    let stop = &opened.stops[0];
    assert_eq!(stop.packages[0].driver_aid.as_deref(), Some("606"));
    assert!(stop.packages[0].animal);
    assert!(!stop.packages[0].details_loaded);

    // First expand calls trDetails once per task type.
    let fetched = map::stop_details(
        &state,
        access,
        member.clone(),
        route_id.clone(),
        stop.id.clone(),
        None,
    )
    .await
    .unwrap();
    if matches!(reply, StopReply::EmptyPickup) {
        assert!(fetched.parcels.is_empty());
        assert!(
            fetched
                .retry_after_ms
                .is_some_and(|ms| ms > 15_000 && ms <= 30_000)
        );
        server.await.unwrap();
        return;
    }
    assert_eq!(fetched.parcels.len(), 1, "Only the pickup was answered");
    assert!(fetched.retry_after_ms.is_some());
    assert_eq!(fetched.parcels[0].tote.as_deref(), Some("Yellow 427"));
    assert_eq!(
        fetched.parcels[0].notes,
        vec!["Leave behind porch pillar", "Front door receive"]
    );
    assert_eq!(fetched.parcels[0].access_codes, vec!["#4482"]);

    // The cached route also has the successful part.
    let opened = map::detail(&state, access, member.clone(), route_id.clone(), None, None)
        .await
        .unwrap();
    assert_ne!(opened.cursor, unhydrated);
    assert!(opened.stops[0].packages[0].details_loaded);
    assert!(!opened.stops[0].packages[1].details_loaded);
    if fail_delivery {
        server.await.unwrap();
        return;
    }
    // Second expand within the omission cooldown makes zero calls.
    let cached = map::stop_details(
        &state,
        access,
        member.clone(),
        route_id.clone(),
        stop.id.clone(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(cached.parcels[0].tote.as_deref(), Some("Yellow 427"));

    // Next poll sees the package DELIVERED (no bagName in Cortex anymore): tote stays preserved!
    refreshed.publish(&dsp);
    let after = map::detail(
        &state,
        access,
        member.clone(),
        route_id,
        Some(routes.drivers[0].assignment_at),
        Some(&opened.cursor),
    )
    .await
    .unwrap();
    assert!(map::updates::patch(&dsp, &unhydrated, &after).is_none());
    // The delivery also acquired the pickup's tote via tracking. Both
    // stops changed, so send a full answer rather than two replacements.
    assert!(opened.stops[1].packages[0].tote.is_none());
    assert_eq!(
        after.stops[1].packages[0].tote.as_deref(),
        Some("Yellow 427")
    );
    assert!(map::updates::patch(&dsp, &opened.cursor, &after).is_none());
    let counts: std::collections::HashMap<_, _> =
        refreshed_counts.publish(&dsp).into_iter().collect();
    assert_eq!(counts["detail_comparisons"], 1);
    assert_eq!(counts["detail_skip_candidates"], 1);
    assert_eq!(counts["detail_skip_misses"], 1);
    assert_eq!(counts["detail_would_skip"], 1);
    assert_eq!(counts["detail_would_miss"], 1);
    assert_eq!(counts["detail_changed_delivery"], 1);
    assert_eq!(counts["detail_changed_tote"], 1);
    assert_eq!(counts["detail_changed_issue"], 1);
    assert_eq!(counts["detail_changed_eta"], 1);
    assert_eq!(counts["detail_changed_routing"], 0);
    let parcel_after = &after.stops[0].packages[0];
    assert_eq!(parcel_after.status, "delivered");
    assert_eq!(parcel_after.tote.as_deref(), Some("Yellow 427"));
    assert_eq!(parcel_after.access_codes, vec!["#4482"]);
    assert!(parcel_after.details_loaded);
    server.await.unwrap();
}
