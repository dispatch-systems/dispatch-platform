//! Requests for a demo: the address the public site sends each to, signed, the one the mail
//! Worker sends each answer to an owner's reply to, and what a platform owner reads, changes
//! and writes of them.
use crate::{
    Changes, Error, Result, State,
    db::{Store, now},
    ensure,
    foundation::{config::Site, validate as v},
    platform_owner::{
        api::types::{DemoReplied, DemoStatus},
        demo_requests::{Answer, Asked, answers_secret, secret, signed},
    },
    server::http::{
        input::{Input, Reply},
        middleware,
        route::{PlatformOwner, Route, User, protocol, read, write},
    },
};
use axum::{
    extract::Request,
    http::Method,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Where the site sends what a visitor asked, at the platform owner's address alone.
const INTAKE_PATH: &str = "/demo-requests";
/// Where the mail Worker sends an answer to an owner's reply, at that address alone.
const ANSWERS_PATH: &str = "/demo-replies";

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/platform/demo-requests", PlatformOwner, requests),
        read(
            "/api/platform/demo-requests/new",
            PlatformOwner,
            new_requests,
        ),
        write(
            "/api/platform/demo-requests/{id}/status",
            PlatformOwner,
            set_status,
        ),
        write(
            "/api/platform/demo-requests/{id}/delete",
            PlatformOwner,
            delete,
        ),
        read(
            "/api/platform/demo-requests/{id}/messages",
            PlatformOwner,
            conversation,
        ),
        write(
            "/api/platform/demo-requests/{id}/reply",
            PlatformOwner,
            reply,
        ),
        write(
            "/api/platform/demo-requests/{id}/read",
            PlatformOwner,
            mark_read,
        ),
        protocol(Method::POST, INTAKE_PATH, |state, request| {
            Box::pin(intake(state, request))
        }),
        protocol(Method::POST, ANSWERS_PATH, |state, request| {
            Box::pin(answers(state, request))
        }),
    ]
}

fn requests(db: &Store, _: &User, _: &Input) -> Result<Reply> {
    Reply::of(&db.demo_requests()?)
}
fn new_requests(db: &Store, _: &User, _: &Input) -> Result<Reply> {
    Reply::of(&db.new_demo_requests()?)
}
fn set_status(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["status"])?;
    let status = input.body["status"]
        .as_str()
        .and_then(DemoStatus::parse)
        .ok_or_else(|| Error::new("invalid_input", 400))?;
    db.set_demo_request_status(&owner.user.id, input.param("id"), status)?;
    // Every request as it now stands, which the page shows in place of what it had read.
    Reply::of(&db.demo_requests()?)
}
fn delete(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.delete_demo_request(&owner.user.id, input.param("id"))?;
    // As a change of status answers: every request left.
    Reply::of(&db.demo_requests()?)
}

fn conversation(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    Reply::of(&db.demo_conversation(&owner.user, input.param("id"))?)
}
fn reply(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["text"])?;
    // How long it may be is the reply's to say, counted as the page's box counts it.
    let text = input.body["text"]
        .as_str()
        .ok_or_else(|| Error::new("invalid_input", 400))?
        .trim();
    ensure(!text.is_empty(), "invalid_input", 400)?;
    let id = input.param("id");
    db.reply_to_demo_request(&owner.user, id, text)?;
    // The reply may have moved the request on and is now the last thing written about it.
    Reply::of(&DemoReplied {
        requests: db.demo_requests()?,
        conversation: db.demo_conversation(&owner.user, id)?,
    })
}
fn mark_read(db: &Store, _: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["through"])?;
    let through = v::text(&input.body, "through", 1, 64)?;
    db.read_demo_request(input.param("id"), through)?;
    Reply::of(&db.demo_requests()?)
}

async fn intake(state: Arc<State>, request: Request) -> Response {
    let kept = async {
        let sent = signed_body(&state, request, INTAKE_PATH, secret(&state.config)).await?;
        let asked = Asked::of(&sent)?;
        state
            .write(Changes::Everything, move |db| db.keep_demo_request(&asked))
            .await
    };
    answer(kept.await)
}
async fn answers(state: Arc<State>, request: Request) -> Response {
    let kept = async {
        let secret = answers_secret(&state.config);
        let sent = signed_body(&state, request, ANSWERS_PATH, secret).await?;
        let answer = Answer::of(&sent)?;
        state
            .write(Changes::Everything, move |db| db.keep_demo_answer(&answer))
            .await
    };
    answer(kept.await)
}
fn answer(kept: Result<()>) -> Response {
    match kept {
        Ok(()) => Reply::json(json!({ "ok": true })).into_response(),
        Err(refused) => middleware::failure(refused),
    }
}
/// What was sent to `path`, signed with `secret`. Anywhere but the platform owner's address, or
/// with no secret to check a signature against, there is no such address.
async fn signed_body(
    state: &Arc<State>,
    request: Request,
    path: &'static str,
    secret: Option<String>,
) -> Result<Value> {
    let (parts, body) = request.into_parts();
    middleware::address(state, &parts, path)?;
    let secret = secret
        .filter(|_| parts.extensions.get::<Site>() == Some(&Site::Admin))
        .ok_or_else(|| Error::new("not_found", 404))?;
    let body = middleware::bytes(body).await?;
    let body = std::str::from_utf8(&body).map_err(|_| Error::new("invalid_input", 400))?;
    ensure(
        signed(&secret, &parts.headers, body, now() / 1000),
        "demo_request_unsigned",
        401,
    )?;
    serde_json::from_str(body).map_err(|_| Error::new("invalid_input", 400))
}
