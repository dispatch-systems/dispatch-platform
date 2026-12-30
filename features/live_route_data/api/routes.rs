//! Neither live response is a cached dashboard read.
use crate::backend::{history, lookups, map, numbers, overlay};
use dispatch_core::{
    Result, State,
    db::Store,
    ensure,
    foundation::validate,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Grant, Member, PlatformOwner, Route, async_get, async_post, page, read},
    },
};
use std::sync::Arc;

pub(crate) const VIEW: Dsp = Dsp("live_route_data.view");

pub fn routes() -> Vec<Route> {
    vec![
        page(numbers::PATH, |state, request| {
            Box::pin(async move { numbers::tile(&state.config, request).await })
        }),
        async_get("/api/platform/map-data", PlatformOwner, history::read),
        read(
            "/api/platform/map-data/lookups",
            PlatformOwner,
            |_, _, input| {
                validate::fields(&input.query, &[])?;
                Ok(lookups::totals())
            },
        ),
        async_post("/api/dsp/live-routes/lookups", VIEW, lookups::report),
        read("/api/dsp/live-routes", VIEW, roster),
        read("/api/dsp/live-route-stops", VIEW, overview),
        async_get(
            "/api/dsp/live-routes/addresses/{version}/{x}/{y}",
            VIEW,
            addresses,
        ),
        async_get(
            "/api/dsp/live-routes/map-data/current",
            VIEW,
            current_overlay,
        ),
        async_get(
            "/api/dsp/live-routes/map-data/{version}/{z}/{x}/{y}",
            VIEW,
            overlay_tile,
        ),
        async_get("/api/dsp/live-route-updates", VIEW, updates),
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
    Reply::of(&map::routes(db, c.state, c, Some(VIEW))?.0)
}

fn overview(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let popup = input.query["view"] == "stop";
    if popup || input.query["view"] == "route" {
        if popup {
            validate::fields(
                &input.query,
                &["view", "route", "assignment", "scope", "stop"],
            )?;
        } else {
            validate::fields(&input.query, &["view", "route", "assignment", "scope"])?;
        }
        let route = validate::text(&input.query, "route", 1, 128)?;
        let scope = validate::text(&input.query, "scope", 1, 100)?;
        let at =
            assignment(input)?.ok_or_else(|| dispatch_core::Error::new("invalid_input", 400))?;
        if popup {
            let stop = validate::text(&input.query, "stop", 1, 256)?;
            return Reply::of(&map::overview::popup(
                db, c.state, c, route, at, scope, stop,
            )?);
        }
        return Reply::of(&map::overview::opening(db, c.state, c, route, at, scope)?);
    }
    validate::fields(&input.query, &["view", "after", "since"])?;
    let view = validate::text(&input.query, "view", 1, 8)?;
    ensure(
        matches!(view, "drivers" | "all" | "issues"),
        "invalid_input",
        400,
    )?;
    // Older clients use after for full responses on any change.
    let delta = input.query.get("since").is_some();
    let key = if delta { "since" } else { "after" };
    let after = input
        .query
        .get(key)
        .map(|_| validate::text(&input.query, key, 1, 100))
        .transpose()?;
    Reply::of(&map::overview::read(db, c.state, c, view, after, delta)?)
}

async fn updates(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    validate::fields(&input.query, &["after"])?;
    let after = validate::text(&input.query, "after", 1, 100)?.to_owned();
    let member = state.read(move |db| access.authorize(db, &input)).await?;
    Reply::of(&map::gps::updates(&state, member, access, after).await?)
}

fn assignment(input: &Input) -> Result<Option<i64>> {
    input
        .query
        .get("assignment")
        .map(|_| {
            validate::text(&input.query, "assignment", 1, 19)?
                .parse()
                .map_err(|_| dispatch_core::Error::new("invalid_input", 400))
        })
        .transpose()
}

async fn addresses(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let _permit = overlay::admit().await?;
    let (member, input) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            ensure(member.has(overlay::ADDRESSES), "not_found", 404)?;
            validate::fields(&input.query, &[])?;
            Ok((member, input))
        })
        .await?;
    let reply = numbers::addresses(
        &state.config,
        input.param("version"),
        input.param("x"),
        input.param("y"),
    )
    .await?;
    state
        .read(move |db| {
            let member = access.revalidate(db, &member)?;
            ensure(member.has(overlay::ADDRESSES), "not_found", 404)
        })
        .await?;
    Ok(reply)
}

async fn current_overlay(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let _permit = overlay::admit().await?;
    let (member, window) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &["window"])?;
            let window = input
                .query
                .get("window")
                .map(|_| validate::text(&input.query, "window", 8, 8).map(str::to_owned))
                .transpose()?;
            Ok((member, window))
        })
        .await?;
    let current = overlay::current(&state.config, &member.dsp.id, window.as_deref()).await?;
    state.read(move |db| access.revalidate(db, &member)).await?;
    Reply::of(&current)
}

async fn overlay_tile(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let _permit = overlay::admit().await?;
    let (member, input) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &[])?;
            if input.param("z") != "14" {
                ensure(member.has(overlay::ADDRESSES), "not_found", 404)?;
            }
            Ok((member, input))
        })
        .await?;
    let detail = input.param("z") == "15";
    let reply = overlay::tile(
        &state.config,
        &member.dsp.id,
        input.param("version"),
        input.param("z"),
        input.param("x"),
        input.param("y"),
    )
    .await?;
    state
        .read(move |db| {
            let member = access.revalidate(db, &member)?;
            ensure(!detail || member.has(overlay::ADDRESSES), "not_found", 404)
        })
        .await?;
    Ok(reply)
}

async fn detail(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (member, id, assigned, after) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &["assignment", "after"])?;
            let after = input
                .query
                .get("after")
                .map(|_| validate::text(&input.query, "after", 1, 100).map(str::to_owned))
                .transpose()?;
            Ok((
                member,
                decode_id(input.param("id")),
                assignment(&input)?,
                after,
            ))
        })
        .await?;
    let dsp = member.dsp.id.clone();
    let detail = map::detail(
        &state,
        access,
        member,
        id,
        assigned,
        assigned.and(after.as_deref()),
    )
    .await?;
    if let Some(patch) = after.and_then(|base| map::updates::patch(&dsp, &base, &detail)) {
        return Reply::of(&patch);
    }
    Reply::of(&*detail)
}

async fn stop_details(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (member, id, stop_id, assigned) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &["assignment"])?;
            Ok((
                member,
                decode_id(input.param("id")),
                decode_id(input.param("stop")),
                assignment(&input)?,
            ))
        })
        .await?;
    Reply::of(&map::stop_details(&state, access, member, id, stop_id, assigned).await?)
}
