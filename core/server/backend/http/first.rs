//! The dashboard's page with what it asks for first answered in it: which address it's at, who is
//! signed in there and, at a DSP's own address, the DSP's view, its settings and its custom
//! features' code. Asked by the page, each waits on the one before it, a trip there and back
//! each. Every answer is its own route's, asked as the page would ask it, with the page's own
//! cookies: what it says and refuses is that route's alone. Without them the page asks itself, as
//! it does signed out, or when they can't be had at once.
use super::route::Route;
use crate::{State, foundation::observability::RequestTrace};
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, HeaderValue, Method, Request, Uri, header, request::Parts},
    response::Response,
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Duration,
};

const SITE: &str = "/api/site";
const SESSION: &str = "/api/session";
const VIEW: &str = "/api/session/dsp";
const SETTINGS: &str = "/api/dsp/settings";
/// How long the page waits on its answers in all, before it goes without.
const WAIT: Duration = Duration::from_millis(400);
/// The most an answer may hold: more is left for the page to ask.
const MOST: usize = 512 * 1024;

/// What the page asks for first, named for its browser to ask while its scripts are on their way,
/// when it goes without the answers.
pub(super) const ASKED: &str = concat!(
    r#"<link rel="preload" href="/api/site" as="fetch" crossorigin>"#,
    r#"<link rel="preload" href="/api/session" as="fetch" crossorigin>"#,
);

/// `page`, the dashboard's, with its first answers in place of `ASKED`, for a browser showing it to
/// someone signed in; none without them.
pub(super) async fn answered(state: &Arc<State>, parts: &Parts, page: &str) -> Option<Response> {
    if parts.method != Method::GET || !shown(&parts.headers) {
        return None;
    }
    let answers = tokio::time::timeout(WAIT, answers(state, parts))
        .await
        .ok()??;
    let page = page.replacen(ASKED, &written(&answers), 1);
    let mut response = Response::new(Body::from(page));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Some(response)
}

/// Whether a browser asks for the page to show it, carrying cookies: not ahead of someone going
/// there, which opens nothing yet.
fn shown(headers: &HeaderMap) -> bool {
    let is = |name: &str, value: &str| headers.get(name).is_some_and(|v| v == value);
    headers.contains_key(header::COOKIE)
        && is("sec-fetch-dest", "document")
        && !headers.contains_key("sec-purpose")
}

/// Each answer by its address: the DSP's while the session names it as one to open.
async fn answers(state: &Arc<State>, page: &Parts) -> Option<Map<String, Value>> {
    let (site, session) = tokio::join!(
        ask(state, page, SITE, None, &[]),
        ask(state, page, SESSION, None, &[]),
    );
    let (site, session) = (site?, session?);
    let mut answers = Map::new();
    let dsp = site["dsp"]["id"].clone();
    let opens = |each: &Value| dsp.is_string() && each["id"] == dsp;
    if session["dsps"].as_array()?.iter().any(opens) {
        let csrf = [("x-csrf-token", session["csrf"].as_str()?)];
        let opened = ask(state, page, VIEW, Some(json!({ "dspId": dsp })), &csrf).await;
        if let Some(view) = opened {
            let token = [("x-dispatch-view", view["token"].as_str()?)];
            let settings = ask(state, page, SETTINGS, None, &token).await;
            answers.extend(settings.map(|settings| (SETTINGS.to_owned(), settings)));
            answers.insert(VIEW.to_owned(), view);
        }
    }
    answers.insert(SITE.to_owned(), site);
    answers.insert(SESSION.to_owned(), session);
    Some(answers)
}

/// The answer of the route at `path` to the page's own request, posting `body` when there's one:
/// none when it refuses.
async fn ask(
    state: &Arc<State>,
    page: &Parts,
    path: &'static str,
    body: Option<Value>,
    headers: &[(&'static str, &str)],
) -> Option<Value> {
    static ROUTES: LazyLock<HashMap<&'static str, Route>> = LazyLock::new(|| {
        let first = |route: &Route| [SITE, SESSION, VIEW, SETTINGS].contains(&route.path);
        let routes = super::table().into_iter().filter(first);
        routes.map(|route| (route.path, route)).collect()
    });
    let (method, body) = match body {
        Some(body) => (Method::POST, Body::from(body.to_string())),
        None => (Method::GET, Body::empty()),
    };
    let mut request = Request::new(body);
    *request.method_mut() = method;
    *request.uri_mut() = Uri::from_static(path);
    *request.headers_mut() = page.headers.clone();
    *request.extensions_mut() = page.extensions.clone();
    // The request log's line is the page's.
    request.extensions_mut().insert(RequestTrace::default());
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().ok()?);
    }
    let answer = ROUTES
        .get(path)?
        .answer(state.clone(), request)
        .await
        .ok()?;
    let answer = to_bytes(answer.into_body(), MOST).await.ok()?;
    serde_json::from_slice(&answer).ok()
}

/// The answers as the page holds them, `core/shell/frontend/runtime/first-answers.ts` reading
/// them, with its custom features' code named for the browser to fetch at once.
fn written(answers: &Map<String, Value>) -> String {
    let mut code = String::new();
    let frontends = answers
        .get(VIEW)
        .and_then(|view| view["custom"]["frontends"].as_array());
    for frontend in frontends.into_iter().flatten() {
        if let Some(url) = frontend["url"].as_str().filter(|url| plain(url)) {
            code += &format!(r#"<link rel="modulepreload" href="{url}">"#);
        }
        for style in frontend["styles"].as_array().into_iter().flatten() {
            if let Some(url) = style.as_str().filter(|url| plain(url)) {
                code += &format!(r#"<link rel="preload" href="{url}" as="style">"#);
            }
        }
    }
    // Data in a page ends at the first `</script`, whatever holds it.
    let answers = Value::Object(answers.clone())
        .to_string()
        .replace('<', "\\u003c");
    format!(r#"{code}<script type="application/json" id="first-answers">{answers}</script>"#)
}
/// Whether an address is written as it is in an attribute.
fn plain(url: &str) -> bool {
    url.starts_with('/') && !url.contains(['"', '&', '<', '>'])
}

#[cfg(test)]
#[path = "../../tests/backend/http/first.rs"]
mod tests;
