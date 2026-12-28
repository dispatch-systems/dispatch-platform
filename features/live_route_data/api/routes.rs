//! Neither live response is a cached dashboard read.
use crate::backend::{map, numbers};
use dispatch_core::{
    Result, State,
    db::Store,
    foundation::validate,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Grant, Member, Route, async_get, page, read},
    },
};
use std::sync::Arc;

const VIEW: Dsp = Dsp("live_route_data.view");

pub fn routes() -> Vec<Route> {
    vec![
        page(numbers::PATH, |state, request| {
            Box::pin(async move { numbers::tile(&state.config, request).await })
        }),
        read("/api/dsp/live-routes", VIEW, roster),
        async_get(
            "/api/dsp/live-routes/addresses/{version}/{x}/{y}",
            VIEW,
            addresses,
        ),
        async_get("/api/dsp/live-routes/{id}", VIEW, detail),
        async_get("/api/dsp/live-routes/{id}/stops/{stop}", VIEW, stop_details),
    ]
}

fn decode_id(raw: &str) -> String {
    // Path parameters arrive encoded. Only these two characters in a Cortex
    // token need encoding by encodeURIComponent. Selection still requires an exact match.
    raw.replace("%23", "#")
        .replace("%3A", ":")
        .replace("%3a", ":")
}

fn roster(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    validate::fields(&input.query, &[])?;
    Reply::of(&map::routes(db, c.state, c)?)
}

async fn addresses(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let input = state
        .read(move |db| {
            access.authorize(db, &input)?;
            validate::fields(&input.query, &[])?;
            Ok(input)
        })
        .await?;
    numbers::addresses(
        &state.config,
        input.param("version"),
        input.param("x"),
        input.param("y"),
    )
    .await
}

async fn detail(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (member, id) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &[])?;
            Ok((member, decode_id(input.param("id"))))
        })
        .await?;
    Reply::of(&*map::detail(&state, access, member, id).await?)
}

async fn stop_details(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (member, id, stop_id) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &[])?;
            Ok((
                member,
                decode_id(input.param("id")),
                decode_id(input.param("stop")),
            ))
        })
        .await?;
    Reply::of(&map::stop_details(&state, access, member, id, stop_id).await?)
}
