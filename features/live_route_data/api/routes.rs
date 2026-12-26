//! Neither live response is a cached dashboard read.
use crate::backend::map;
use dispatch_core::{
    Result, State,
    db::Store,
    foundation::validate,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Grant, Member, Route, async_get, read},
    },
};
use std::sync::Arc;

const VIEW: Dsp = Dsp("live_route_data.view");

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/live-routes", VIEW, roster),
        async_get("/api/dsp/live-routes/{id}", VIEW, detail),
    ]
}

fn roster(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    validate::fields(&input.query, &[])?;
    Reply::of(&map::routes(db, c.state, c)?)
}

async fn detail(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (member, id) = state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            validate::fields(&input.query, &[])?;
            // Path parameters arrive encoded. Only these two characters in a Cortex
            // token need encoding by encodeURIComponent. Selection still requires an exact match.
            let id = input
                .param("id")
                .replace("%23", "#")
                .replace("%3A", ":")
                .replace("%3a", ":");
            Ok((member, id))
        })
        .await?;
    Reply::of(&*map::detail(&state, access, member, id).await?)
}
