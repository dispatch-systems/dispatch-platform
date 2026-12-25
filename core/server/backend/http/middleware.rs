//! What every request passes through before and after its route: the request
//! log, the security headers, the Host and Origin checks, and the parsing of a
//! request into an [`Input`].
use super::{input::Input, route::Route};
use crate::{
    Error, Result, State, ensure,
    foundation::{
        config::Site,
        crypto,
        observability::{self, RequestContext, RequestTrace},
    },
    manifest::{Loads, registry},
};
use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{ConnectInfo, Request, State as AxumState},
    http::{HeaderName, Method, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const BODY_LIMIT: usize = 64 * 1024;
const BODY_TIMEOUT: Duration = Duration::from_secs(15);

// A failed request's error code, and the limiter behind a busy refusal, carried to the
// request log.
#[derive(Clone)]
struct Failure {
    code: String,
    admission_origin: Option<&'static str>,
}

pub fn failure(error: Error) -> Response {
    let code = error.code.clone();
    let admission_origin = error.admission_origin();
    let mut response = error.into_response();
    response.extensions_mut().insert(Failure {
        code,
        admission_origin,
    });
    response
}
/// A response a handler made itself, with the error code the request log should carry.
pub fn noted(mut response: Response, code: &str) -> Response {
    response.extensions_mut().insert(Failure {
        code: code.to_owned(),
        admission_origin: None,
    });
    response
}

/// What the log says of a request so far, as it comes.
fn begun(state: &State, request: &Request) -> Result<RequestContext> {
    Ok(RequestContext {
        request_id: Some(crypto::id("req")?),
        route: Some(super::request_label(request.uri().path())),
        // Any request carrying a genuine agent's session is marked, whichever route it reaches
        // and whether or not that route asks who is signed in.
        agent_session: crate::accounts::browser::agent_request(
            request.headers(),
            &state.key,
            &state.config,
        ),
        ..RequestContext::default()
    })
}

/// Logs a request once it's answered, counting one the server failed: a 503 only says to try
/// again.
fn log(
    state: &State,
    trace: &RequestTrace,
    method: &Method,
    started: Instant,
    response: &Response,
) {
    let status = response.status().as_u16();
    if status == 500 {
        state.faults.note(crate::db::now());
    }
    let level = match status {
        500.. => "error",
        400.. => "warn",
        _ => "info",
    };
    let failure = response.extensions().get::<Failure>();
    let error = failure.map(|f| f.code.clone());
    let admission_origin = failure.and_then(|f| f.admission_origin);
    let context = trace.lock().unwrap_or_else(|poison| poison.into_inner());
    let mut fields = json!({
        "requestId":context.request_id,
        "method":method.as_str(),
        "route":context.route,
        "actorId":context.actor,
        "dspId":context.tenant,
        "account":context.account,
        "client":context.client,
        "bulk":context.bulk,
        "status":status,
        "elapsedMs":started.elapsed().as_millis(),
        "error":error
    });
    if let Some(origin) = admission_origin {
        fields["admissionOrigin"] = json!(origin);
    }
    if context.agent_session {
        fields["agentSession"] = json!(true);
    }
    if let Some(page) = &context.page {
        fields["page"] = json!(page);
    }
    observability::event(level, "http.request", fields);
}

/// `route`'s answer to `request`, which the server asks for the page it's serving (`first`):
/// logged as one a browser sends, naming the page's.
pub(super) async fn within(
    state: &Arc<State>,
    page: &RequestTrace,
    route: &Route,
    mut request: Request,
) -> Result<Response> {
    let started = Instant::now();
    let method = request.method().clone();
    let mut context = begun(state, &request)?;
    {
        let page = page.lock().unwrap_or_else(|poison| poison.into_inner());
        context.page = page.request_id.clone();
        context.client = page.client.clone();
    }
    let trace = Arc::new(Mutex::new(context));
    request.extensions_mut().insert(trace.clone());
    let response = observability::REQUEST_TRACE
        .scope(trace.clone(), route.serve(state.clone(), request))
        .await;
    log(state, &trace, &method, started, &response);
    Ok(response)
}

pub async fn pipeline(
    AxumState(state): AxumState<Arc<State>>,
    mut request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let mut context = match begun(&state, &request) {
        Ok(context) => context,
        Err(error) => return error.into_response(),
    };
    let request_id = context.request_id.clone().unwrap_or_default();
    context.client = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .and_then(|peer| {
            state
                .config
                .trusted_proxy
                .client_ip(peer.0.ip(), request.headers())
                .ok()
        })
        .map(|ip| {
            crypto::sign(
                &state.key,
                &format!("client:{}:{ip}", crate::db::now() / 86400000),
            )
        });
    let trace = Arc::new(Mutex::new(context));
    request.extensions_mut().insert(trace.clone());
    let agent = request.uri().path().starts_with("/api/v1/");
    let mut custom_audience = super::assets::Audience::default();
    let mut response = match admit(&state, &request) {
        Ok(site) => {
            let (mut parts, body) = request.into_parts();
            parts.extensions.insert(site);
            let audience = super::assets::audience(&state, &parts).await;
            parts.extensions.insert(audience.clone());
            custom_audience = audience;
            observability::REQUEST_TRACE
                .scope(trace.clone(), next.run(Request::from_parts(parts, body)))
                .await
        }
        Err(error) => failure(error),
    };
    if agent {
        agent_challenge(&state, &mut response);
    }
    log(&state, &trace, &method, started, &response);
    // Nothing shows the dashboard's pages in a frame but its own, and of those only a
    // feature's frame.
    let framed = response
        .extensions()
        .get::<super::frame::Framed>()
        .is_some();
    let headers = response.headers_mut();
    headers.insert("x-request-id", request_id.parse().unwrap());
    if state.config.origin.starts_with("https://") {
        headers.insert(
            "strict-transport-security",
            "max-age=31536000".parse().unwrap(),
        );
    }
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
        (
            "x-frame-options",
            if framed { "SAMEORIGIN" } else { "DENY" },
        ),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "permissions-policy",
            concat!(
                "accelerometer=(), camera=(), geolocation=(), gyroscope=(), microphone=(), ",
                "payment=(), usb=(), publickey-credentials-create=(self), ",
                "publickey-credentials-get=(self)"
            ),
        ),
    ] {
        headers.insert(HeaderName::from_static(name), value.parse().unwrap());
    }
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert("no-store".parse().unwrap());
    // A page that runs an outside service's scripts, such as Google's picker, sets its own
    // rules for them; every other response gets the dashboard's.
    headers
        .entry("cross-origin-opener-policy")
        .or_insert("same-origin".parse().unwrap());
    let development = state.config.development;
    // What features' pages load from outside (`page_sources`), beside the dashboard's own.
    let outside = |loads| {
        let origins: std::collections::BTreeSet<_> = registry()
            .page_sources()
            .filter(|(feature, each)| each.loads == loads && custom_audience.sees(feature.owner))
            .filter_map(|(_, each)| each.at(&state.config))
            .collect();
        origins
            .iter()
            .map(|origin| format!(" {origin}"))
            .collect::<String>()
    };
    // Named only where a page shows one of another address: unnamed, `default-src` holds frames.
    let frames = match outside(Loads::Frames) {
        origins if origins.is_empty() => origins,
        origins => format!("frame-src 'self'{origins}; "),
    };
    let csp = format!(
        "default-src 'self'; script-src 'self'{}; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:{}; media-src 'self' blob:; connect-src 'self' blob:{}{}; \
         font-src 'self'; {frames}object-src 'none'; \
         base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
        if development { " 'unsafe-inline'" } else { "" },
        outside(Loads::Images),
        outside(Loads::Calls),
        if development { " ws:" } else { "" }
    );
    headers
        .entry("content-security-policy")
        .or_insert(csp.parse().unwrap());
    response
}

// What an agent needs to recover: where and how to sign in, as the agents' piece words the
// challenge for the code it was refused with, and when to try again.
fn agent_challenge(state: &State, response: &mut Response) {
    let status = response.status().as_u16();
    let code = response
        .extensions()
        .get::<Failure>()
        .map(|failure| failure.code.clone());
    let headers = response.headers_mut();
    match status {
        401 => {
            if let Some(agents) = registry().agents
                && let Ok(value) = (agents.challenge)(&state.config, code.as_deref()).parse()
            {
                headers.insert(header::WWW_AUTHENTICATE, value);
            }
        }
        // Calls use a rolling minute. Sixty seconds is a safe upper bound even when the
        // oldest admitted call is about to leave the window.
        429 => {
            headers.insert(header::RETRY_AFTER, 60.into());
        }
        // The server is busy for a moment, as while a collection writes.
        503 => {
            headers.insert(header::RETRY_AFTER, 5.into());
        }
        _ => {}
    }
}

// Only one of the server's addresses, or this machine, may address the server, and only
// the pages of the address a request came to may send its API anything but a read.
fn admit(state: &State, request: &Request) -> Result<Site> {
    let header = |name| request.headers().get(name).and_then(|v| v.to_str().ok());
    let host = header(header::HOST).unwrap_or("");
    let site = state
        .config
        .site(host)
        .ok_or_else(|| Error::new("invalid_host", 400))?;
    let reads = [Method::GET, Method::HEAD, Method::OPTIONS];
    if request.uri().path().starts_with("/api/") && !reads.contains(request.method()) {
        // The agent API takes only a key, which is its own proof from wherever it runs, and
        // refuses any request carrying a session. The Origin check that guards a browser's
        // cookies has nothing to guard there, and a request without a key is told to bring
        // one, as MCP clients expect.
        let agent = request.uri().path().starts_with("/api/v1/");
        let origin = header(header::ORIGIN);
        ensure(
            agent || origin == Some(&state.config.site_origin(&site)),
            "invalid_origin",
            403,
        )?;
        // JSON, or a file for a route that takes uploads, which checks it is one.
        let kind = header(header::CONTENT_TYPE).and_then(|v| v.split(';').next());
        ensure(
            matches!(kind, Some("application/json" | "application/octet-stream")),
            "json_required",
            415,
        )?;
    }
    Ok(site)
}
/// Refuses a body that isn't JSON: every route's but an upload's.
pub(super) fn json_only(parts: &Parts) -> Result<()> {
    let kind = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next());
    let reads = [Method::GET, Method::HEAD, Method::OPTIONS];
    ensure(
        reads.contains(&parts.method) || kind != Some("application/octet-stream"),
        "json_required",
        415,
    )
}

/// Parses a request the way every route and the unmatched answer expect it:
/// only GET and POST exist, a query names each key once, and a body is JSON
/// of at most 64 KiB that arrives within 15 seconds.
pub async fn input(state: &State, request: Request, pattern: &'static str) -> Result<Input> {
    let (parts, body) = request.into_parts();
    let mut input = head(state, &parts, pattern)?;
    json_only(&parts)?;
    let body = bytes(body).await?;
    if input.method == Method::POST {
        input.body = serde_json::from_slice(&body)?;
    }
    if ["/api/auth/login", "/api/auth/forgot-password"].contains(&pattern) {
        input
            .trace
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .account = input
            .body
            .get("email")
            .and_then(Value::as_str)
            .filter(|email| email.len() <= 254)
            .map(|email| {
                crypto::sign(
                    &state.key,
                    &format!("account:{}", email.trim().to_lowercase()),
                )
            });
    }
    Ok(input)
}

/// What `input` reads before the body: the method, the query, the client's address and
/// the request's trace. A route that reads its own body, as the MCP server does, starts here.
pub fn head(state: &State, parts: &Parts, pattern: &'static str) -> Result<Input> {
    let known = [Method::GET, Method::POST].contains(&parts.method);
    ensure(known, "not_found", 404)?;
    let mut query = serde_json::Map::new();
    for (k, value) in url::form_urlencoded::parse(parts.uri.query().unwrap_or("").as_bytes()) {
        ensure(!query.contains_key(k.as_ref()), "invalid_input", 400)?;
        query.insert(k.into_owned(), json!(value));
    }
    let ip = address(state, parts, pattern)?;
    let site = parts
        .extensions
        .get::<Site>()
        .cloned()
        .ok_or_else(|| Error::new("invalid_host", 400))?;
    let trace = parts
        .extensions
        .get::<observability::RequestTrace>()
        .cloned()
        .unwrap_or_default();
    {
        let mut context = trace.lock().unwrap_or_else(|poison| poison.into_inner());
        context.route = Some(pattern);
        context.bulk =
            query.get("limit").is_some_and(|value| value == "all") || pattern.ends_with("/export");
    }
    Ok(Input {
        path: parts.uri.path().to_owned(),
        method: parts.method.clone(),
        headers: parts.headers.clone(),
        body: Value::Null,
        query: Value::Object(query),
        ip,
        site,
        owner: parts
            .extensions
            .get::<super::input::FeatureOwner>()
            .map(|owner| owner.0),
        trace,
        pattern,
    })
}

/// The client's address, for a handler that reads its own request; the request log then
/// names the route by its registered pattern.
pub fn address(state: &State, parts: &Parts, pattern: &'static str) -> Result<String> {
    if let Some(trace) = parts.extensions.get::<observability::RequestTrace>() {
        trace
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .route = Some(pattern);
    }
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|v| v.0.ip())
        .ok_or_else(|| Error::new("client_address_unavailable", 500))?;
    state.config.trusted_proxy.client_ip(peer, &parts.headers)
}

/// A request's body: at most 64 KiB, arriving within 15 seconds.
pub async fn bytes(body: Body) -> Result<Bytes> {
    tokio::time::timeout(BODY_TIMEOUT, to_bytes(body, BODY_LIMIT))
        .await
        .map_err(|_| Error::new("request_timeout", 408))?
        .map_err(|_| Error::new("request_too_large", 413))
}

#[cfg(test)]
#[path = "../../tests/backend/http/middleware.rs"]
mod tests;
