//! Automated texts, as any feature or agent tool uses it without depending on Dispatch Phone:
//! a text an automation sends from the DSP's dispatch phones, once however often it's asked
//! for, handed to a phone no faster than it sends, and how each went. Dispatch Phone exposes it
//! as `automated_texts`.
use dispatch_core::{Result, db::Store};

/// The longest text an automation may send, in characters.
pub const MOST_BODY: usize = 1000;
/// The longest name an automation is shown by, in characters.
pub const MOST_NAME: usize = 80;
/// The longest a text may wait to be handed to a phone, in milliseconds: `until`, at most this
/// long after it's asked for.
pub const LONGEST_WAIT_MS: i64 = 24 * 60 * 60 * 1000;

/// Sends a DSP's automated texts from its dispatch phones, and says how each went.
pub trait AutomatedTexts: Send + Sync {
    /// Why a text asked for now wouldn't be handed to a phone yet, or none when it would. One
    /// asked for all the same waits for a phone until its `until`.
    fn unready(&self, db: &Store, dsp: &str) -> Result<Option<Unready>>;
    /// Asks for `text` to be sent: kept in the caller's write, then handed to a phone by the
    /// minute's upkeep, the earliest asked first. One whose key was asked before changes
    /// nothing, so asking again after a restart never sends a second. Refused with
    /// `invalid_input`: a key or an automation that isn't 1 to 64 letters, digits, `_` or `-`,
    /// a name empty or over `MOST_NAME`, a body empty or over `MOST_BODY`, a number that isn't
    /// a phone number, or an `until` past or over `LONGEST_WAIT_MS` away.
    fn ask(&self, db: &Store, dsp: &str, text: &Asked<'_>) -> Result<()>;
    /// How each of `keys` asked for went, in their order: one never asked is left out.
    fn outcomes(&self, db: &Store, dsp: &str, keys: &[String]) -> Result<Vec<(String, Outcome)>>;
}

/// A text to send.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The caller's own name for this text, to ask for it once and read how it went.
    pub key: &'a str,
    /// The automation it's for, by the ID its feature gives it: its texts in a conversation are
    /// one sender's.
    pub automation: &'a str,
    /// The name the conversation shows it under, where a member's goes, as "Shift reminder".
    pub name: &'a str,
    /// The number it goes to, as written.
    pub to: &'a str,
    pub body: &'a str,
    /// The latest it may be handed to a phone, in milliseconds since the epoch: still waiting
    /// then, it fails as too late.
    pub until: i64,
}

/// Why no phone would take a text now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unready {
    /// The DSP has paired no dispatch phone.
    NoPhone,
    /// Every dispatch phone is offline.
    PhoneOffline,
}

/// How a text asked for went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Kept, not yet handed to a phone.
    Waiting,
    /// Handed to a phone, which hasn't said how it went.
    Sending,
    Sent,
    Delivered,
    /// Never sent, and why: `too_late`, `phones_none` or `phones_offline` for one no phone took
    /// by its `until`, `phones_offline` or `phones_removed` for one its phone never started, or
    /// the phone's own words, as "No service".
    Failed(String),
}

/// What sends the DSP's automated texts: only while Dispatch Phone is on there.
pub fn for_dsp(db: &Store, dsp: &str) -> Result<Option<&'static dyn AutomatedTexts>> {
    dispatch_core::manifest::exposes::for_dsp::<dyn AutomatedTexts>(db, dsp)
}
