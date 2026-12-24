//! Slack persistence in each DSP's database. Each write keeps its transaction boundary;
//! conversation and group settlement share the same rules and change notifications.
pub(crate) mod catch_up;
pub(crate) mod conversations;
pub(crate) mod messages;
mod migrations;
pub(crate) mod replies;
pub(crate) mod settlement;

pub(crate) use migrations::{add_done_places, add_groups};

#[cfg(test)]
#[path = "../../../tests/backend/slack/storage.rs"]
mod tests;
