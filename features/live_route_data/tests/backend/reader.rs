//! When a live read opens the DSP's browser rather than reading natively: as the ladder answers
//! each read, its native reader failing or not.
use super::*;

/// A browser read the day and handed back a native reader.
fn browsed(ladder: &mut Ladder) {
    ladder.browsing();
    ladder.browsed();
}

#[test]
fn cortex_briefly_unavailable_fails_a_few_reads_in_a_row_before_one_opens_the_browser() {
    let mut ladder = Ladder::default();
    browsed(&mut ladder);
    ladder.read_natively();
    for _ in 0..2 {
        // Each read fails with no browser, until the third in a row opens it.
        for _ in 0..UNAVAILABLE_READS {
            assert!(ladder.unavailable());
        }
        assert!(!ladder.unavailable());
        browsed(&mut ladder);
        // A whole read starts the count again.
        assert!(ladder.unavailable());
        ladder.read_natively();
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

fn response(status: u16, delay: Option<u64>, body: &str) -> String {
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
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
    let server = tokio::spawn(async move {
        for response in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(stream.read_u8().await.unwrap());
            }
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
fn read_live() -> (tempfile::TempDir, Store, String, Arc<State>) {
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

// Whatever met the throttle, a job too, as a gate is its account's: the account the DSP's last read
// was in, kept live or saved.
#[tokio::test]
async fn a_dsps_reads_are_spaced_while_cortex_throttles_its_account() {
    for saved in [false, true] {
        let (_root, mut store, dsp, state) = read_live();
        let (owner, often) = (testing::a_user(&store), json!({"every":"0.5"}));
        let section = &settings::COLLECTION;
        dispatch_core::settings::save(&store, &dsp, &owner, section, &often, 0, false).unwrap();
        let (session, server) = stand_in(vec![response(429, Some(3600), "")]).await;
        store.config.fixture_url = Some(session.origin.clone());
        let every = || READER.schedule(&store, &dsp).unwrap().unwrap().every();
        assert_eq!(every(), Duration::from_secs(30));

        let request = dispatch_routes::live_request(&store, &dsp).unwrap();
        let lists = routes::fixture(&request).unwrap().lists;
        let scope = lists.scope.clone();
        let revision = store.connection_revision(&dsp, cortex::PROVIDER);
        let revision = revision.unwrap().unwrap();
        if saved {
            collect(&state, &store, &dsp, &request).await;
        } else {
            let kept = dispatch_routes::keep_live(&state, &dsp, lists, revision).await;
            kept.unwrap();
        }
        assert_eq!(every(), Duration::from_secs(30));
        let mut held = Held {
            native: Some(Handed {
                native: Native::new(&session).unwrap(),
                scope,
                revision,
            }),
            ..Held::default()
        };
        let read = held.read_native(&request, revision, &authorized).await;
        assert_eq!(read.err().unwrap().code, "cortex_throttled");
        server.await.unwrap();
        assert_eq!(every(), Duration::from_secs(60), "saved: {saved}");
    }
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
    let told = tokio::time::timeout(Duration::ZERO, state.readers_wake.notified());
    assert!(told.await.is_ok());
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
