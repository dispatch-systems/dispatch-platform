//! Import Files' endpoints, on each workspace's settings: what it's saving, linking channels to
//! folders, and browsing folders to choose one. Each is for those who manage Slack, and the
//! handlers check they see the folders where the DSP keeps its files; each waits outside the
//! database, as it asks where the files are kept, and checks the member again before it writes.
use super::{LINKING, links};
use crate::{
    api::{
        routes::{SETTINGS, team},
        types::SlackImports,
    },
    backend::channel_links::{
        Linking,
        api::{Links, folders, link, move_to, unlink},
    },
};
use dispatch_core::{
    Result, State,
    accounts::Context,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Grant, Route, async_get, async_post},
    },
};
use std::sync::Arc;

pub fn routes() -> Vec<Route> {
    vec![
        async_get(
            "/api/dsp/slack/workspaces/{team}/imports",
            SETTINGS,
            overview,
        ),
        async_get(
            "/api/dsp/slack/workspaces/{team}/imports/folders",
            SETTINGS,
            folders::<ImportFiles>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/imports/links",
            SETTINGS,
            link::<ImportFiles>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/imports/links/{channel}/folder",
            SETTINGS,
            move_to::<ImportFiles>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/imports/links/{channel}/remove",
            SETTINGS,
            unlink::<ImportFiles>,
        ),
    ]
}

/// Import Files, as it links channels.
struct ImportFiles;
impl Links for ImportFiles {
    const LINKING: &'static Linking = &LINKING;
    type Overview = SlackImports;

    async fn overview(state: &Arc<State>, c: &Context, team: &str) -> Result<SlackImports> {
        links::overview(state, c, team).await
    }
}

async fn overview(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.query, &[])?;
    let team = team(input.param("team"))?;
    Reply::of(&links::overview(&state, &c, &team).await?)
}
