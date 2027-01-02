//! The texts and private Slack messages other features' automations ask for, through the contract
//! `exposed` answers: a queue for each (`sms`, `chat`), held for an audit where one is asked
//! (`audited`), how fast a phone is handed its texts (`pace`) and how long what waits has left
//! (`progress`).
pub(crate) mod audited;
pub(crate) mod chat;
pub(crate) mod exposed;
mod pace;
pub(crate) mod private;
mod progress;
pub(crate) mod sms;
