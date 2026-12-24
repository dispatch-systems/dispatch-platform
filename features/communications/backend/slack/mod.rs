//! Slack's direct messages with the DSP's members: reading them, whom to message, answering, and
//! sending what waits to go in the background (`delivery`), both through `post`; the files they
//! carry, and what's kept of them.
pub(crate) mod contacts;
pub(crate) mod conversations;
pub(crate) mod delivery;
pub(crate) mod files;
pub(crate) mod post;
pub(crate) mod reply;
pub(crate) mod sender;
pub(crate) mod storage;
pub(crate) mod text;
