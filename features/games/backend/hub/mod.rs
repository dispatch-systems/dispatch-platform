//! The games hub: a site of its own that the Games page shows in a frame, where a server is given
//! one (`SETTINGS`). Dispatch signs its members in there with `tickets`, keeps it told how each DSP
//! is with `sync`, and asks it how a member's day goes for their Home page with `today`. `calls`
//! is the one place that calls it.
mod calls;
pub(crate) mod storage;
pub(crate) mod sync;
pub(crate) mod tickets;
pub(crate) mod today;

use dispatch_core::{
    Error, Result, accounts::Context, db::Store, ensure, foundation::config::Config,
    tenancy::members::MemberRow,
};
use serde::Serialize;
use std::time::Duration;

/// Its address, and the secret the two sign what they say to each other with. A server without
/// them has no hub.
pub const SETTINGS: &[&str] = &[ORIGIN, SECRET];
pub const ORIGIN: &str = "GAMES_HUB_ORIGIN";
const SECRET: &str = "GAMES_HUB_SECRET";

/// How long the hub has to answer what a page waits for.
const PAGE_WAITS: Duration = Duration::from_secs(2);

pub(crate) struct Hub {
    origin: String,
    secret: String,
    /// False in fixture mode, which never calls it: `calls` answers instead.
    live: bool,
}
impl Hub {
    /// This server's, if it has one.
    pub(crate) fn of(config: &Config) -> Option<Self> {
        Some(Self {
            origin: config.setting(ORIGIN)?,
            secret: config.setting(SECRET)?,
            live: !config.fixture,
        })
    }
    /// The same, for what there is only with a hub.
    pub(crate) fn required(config: &Config) -> Result<Self> {
        Self::of(config).ok_or_else(|| Error::new("not_found", 404))
    }
}

/// One of a DSP's people, as the hub is told of them.
#[derive(Serialize)]
struct Person {
    first: String,
    /// The first letter of their last name, empty without one.
    last: String,
    owner: bool,
    /// An owner's own; nobody else's is told.
    email: Option<String>,
}
impl From<MemberRow> for Person {
    fn from(row: MemberRow) -> Self {
        Self {
            first: row.first_name.trim().to_owned(),
            last: row.last_name.trim().chars().take(1).collect(),
            owner: row.owner,
            email: row.owner.then_some(row.email),
        }
    }
}

/// Who asks, as `asking` reads it again after a wait for the hub: refused once they are no longer
/// let in, or no longer `who`, by their DSP and themselves in it.
fn still(
    asking: impl Fn(&Store) -> Result<Context> + Clone,
    who: (String, String),
) -> impl Fn(&Store) -> Result<Context> + Clone {
    move |db| {
        let c = asking(db)?;
        ensure(
            (&c.dsp.id, &c.acting.id) == (&who.0, &who.1),
            "permission_denied",
            403,
        )?;
        Ok(c)
    }
}
/// Whether whoever is here is the platform owner as nobody in the DSP: the hub's administrator.
fn administers(c: &Context) -> bool {
    c.acting.platform_owner
}

#[cfg(test)]
#[path = "../../tests/backend/hub.rs"]
mod tests;
