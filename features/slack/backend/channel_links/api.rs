//! The endpoints that link a workspace's channels to folders, for each integration that does:
//! browsing folders to choose one, linking a channel, choosing it another folder and unlinking
//! it, each change answered with what the integration then shows in the workspace's settings.
//! Each waits outside the database, as it asks Slack and where the files are kept, and checks
//! the member again before it writes.
use super::Linking;
use crate::api::routes::{channel, folder, team};
use dispatch_core::{
    Result, State,
    accounts::Context,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, optional},
        route::{Dsp, Grant},
    },
};
use serde::Serialize;
use std::{future::Future, sync::Arc};

/// An integration whose settings link channels: its `api.rs` lists these handlers at its paths.
pub(crate) trait Links: 'static {
    const LINKING: &'static Linking;
    /// What it shows in a workspace's settings.
    type Overview: Serialize;

    fn overview(
        state: &Arc<State>,
        c: &Context,
        team: &str,
    ) -> impl Future<Output = Result<Self::Overview>> + Send;
    /// What it does once the channel `channel` is linked, before it answers.
    fn linked(
        _state: &Arc<State>,
        _dsp: &str,
        _team: &str,
        _channel: &str,
    ) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }
}

pub(crate) async fn folders<L: Links>(
    state: Arc<State>,
    input: Input,
    access: Dsp,
) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.query, &["folder"])?;
    let team = team(input.param("team"))?;
    let within = optional(&input.query, "folder", |q, key| {
        folder(v::text(q, key, 1, 128)?)
    })?;
    Reply::of(&super::browse(&state, L::LINKING, &c, &team, within).await?)
}
pub(crate) async fn link<L: Links>(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.body, &["channel", "folder"])?;
    let team = team(input.param("team"))?;
    let linked = channel(v::text(&input.body, "channel", 2, 32)?)?;
    let into = optional(&input.body, "folder", |body, key| {
        folder(v::text(body, key, 1, 128)?)
    })?;
    super::link(&state, L::LINKING, &c, access, &team, &linked, into).await?;
    L::linked(&state, &c.dsp.id, &team, &linked).await?;
    Reply::of(&L::overview(&state, &c, &team).await?)
}
pub(crate) async fn move_to<L: Links>(
    state: Arc<State>,
    input: Input,
    access: Dsp,
) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.body, &["folder"])?;
    let (team, linked) = (team(input.param("team"))?, channel(input.param("channel"))?);
    let into = folder(v::text(&input.body, "folder", 1, 128)?)?;
    super::move_to(&state, L::LINKING, &c, access, &team, linked, into).await?;
    Reply::of(&L::overview(&state, &c, &team).await?)
}
pub(crate) async fn unlink<L: Links>(
    state: Arc<State>,
    input: Input,
    access: Dsp,
) -> Result<Reply> {
    let asked = input.clone();
    let c = state.read(move |db| access.authorize(db, &asked)).await?;
    v::fields(&input.body, &[])?;
    let (team, linked) = (team(input.param("team"))?, channel(input.param("channel"))?);
    super::unlink(&state, L::LINKING, &c, access, &team, linked).await?;
    Reply::of(&L::overview(&state, &c, &team).await?)
}
