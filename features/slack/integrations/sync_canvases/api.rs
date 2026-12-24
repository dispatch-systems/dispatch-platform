//! Sync Canvases' endpoints, on each workspace's settings: what it keeps, linking channels to
//! folders, choosing canvases of a channel's on their own, and browsing folders to choose one.
//! Each is for those who manage Slack, and the handlers check they see the folders where the
//! DSP keeps its files; each waits outside the database, as it asks Slack and where the files
//! are kept, and checks the member again before it writes.
use super::{LINKING, choices, overview::overview};
use crate::{
    api::{
        routes::{SETTINGS, channel, folder, team},
        types::SlackCanvases,
    },
    backend::{
        channel_links::{
            Linking,
            api::{Links, folders, link, move_to, unlink},
        },
        slack,
    },
};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    ensure,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, optional},
        route::{Dsp, Grant, Route, async_get, async_post},
    },
};
use std::sync::Arc;

/// The most canvases one choice takes.
const CHOSEN: usize = 100;

pub fn routes() -> Vec<Route> {
    vec![
        async_get(
            "/api/dsp/slack/workspaces/{team}/canvases",
            SETTINGS,
            canvases,
        ),
        async_get(
            "/api/dsp/slack/workspaces/{team}/canvases/folders",
            SETTINGS,
            folders::<SyncCanvases>,
        ),
        async_get(
            "/api/dsp/slack/workspaces/{team}/canvases/channels/{channel}",
            SETTINGS,
            of_channel,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/canvases/links",
            SETTINGS,
            link::<SyncCanvases>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/canvases/links/{channel}/folder",
            SETTINGS,
            move_to::<SyncCanvases>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/canvases/links/{channel}/remove",
            SETTINGS,
            unlink::<SyncCanvases>,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/canvases/chosen",
            SETTINGS,
            choose,
        ),
        async_post(
            "/api/dsp/slack/workspaces/{team}/canvases/chosen/{canvas}/remove",
            SETTINGS,
            unchoose,
        ),
    ]
}

/// Sync Canvases, as it links channels: a channel's canvases are kept once it's linked.
struct SyncCanvases;
impl Links for SyncCanvases {
    const LINKING: &'static Linking = &LINKING;
    type Overview = SlackCanvases;

    async fn overview(state: &Arc<State>, c: &Context, team: &str) -> Result<SlackCanvases> {
        overview(state, c, team).await
    }
    async fn linked(state: &Arc<State>, dsp: &str, team: &str, channel: &str) -> Result<()> {
        choices::linked(state, dsp, team, channel).await
    }
}

/// A canvas's ID, as Slack writes a file's.
fn canvas(id: &str) -> Result<String> {
    ensure(slack::id(id, &['F']), "invalid_input", 400)?;
    Ok(id.to_owned())
}

async fn canvases(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.query, &[])?;
    let team = team(input.param("team"))?;
    Reply::of(&overview(&state, &c, &team).await?)
}
async fn of_channel(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.query, &[])?;
    let (team, of) = (team(input.param("team"))?, channel(input.param("channel"))?);
    Reply::of(&choices::of_channel(&state, &c, &team, &of).await?)
}
async fn choose(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.body, &["channel", "canvases", "folder"])?;
    let team = team(input.param("team"))?;
    let of = channel(v::text(&input.body, "channel", 2, 32)?)?;
    let chosen = input.body["canvases"]
        .as_array()
        .filter(|chosen| (1..=CHOSEN).contains(&chosen.len()))
        .ok_or_else(|| Error::new("invalid_input", 400))?
        .iter()
        .map(|id| canvas(id.as_str().unwrap_or("")))
        .collect::<Result<Vec<_>>>()?;
    let into = optional(&input.body, "folder", |body, key| {
        folder(v::text(body, key, 1, 128)?)
    })?;
    choices::choose(&state, &c, access, &team, &of, chosen, into).await?;
    Reply::of(&overview(&state, &c, &team).await?)
}
async fn unchoose(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.body, &[])?;
    let (team, chosen) = (team(input.param("team"))?, canvas(input.param("canvas"))?);
    choices::unchoose(&state, &c, access, &team, chosen).await?;
    Reply::of(&overview(&state, &c, &team).await?)
}
