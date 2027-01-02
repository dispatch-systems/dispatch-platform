//! Automated texts and private Slack messages, as any feature or agent tool uses it without depending on Dispatch Phone:
//! a text an automation sends from the one of the DSP's connected phones it names, once however
//! often it's asked for, handed to that phone no faster than it sends, and how each went. Dispatch Phone exposes it
//! as `automated_texts`.
use dispatch_core::{Result, accounts::Context, db::Store};

/// Automated delivery of private document links. The transport sends the full
/// body, while conversations show a placeholder.
pub const PRIVATE_DOCUMENT: &str = "private_document";
/// A private SMS reached its deadline without a result from the phone.
/// A late result can still settle that same attempt.
pub const PRIVATE_UNCONFIRMED: &str = "phones_unconfirmed";

/// The longest text an automation may send, in characters.
pub const MOST_BODY: usize = 1000;
/// The longest name an automation is shown by, in characters.
pub const MOST_NAME: usize = 80;
/// The longest a text may wait to be handed to a phone, in milliseconds: `until`, at most this
/// long after it's asked for.
pub const LONGEST_WAIT_MS: i64 = 24 * 60 * 60 * 1000;

/// A workspace where Dispatch can send private messages.
#[derive(Clone, Debug)]
pub struct ChatWorkspace {
    pub id: String,
    pub name: String,
    pub members: Vec<ChatMember>,
}

/// An active member, by Slack user ID within this workspace.
#[derive(Clone, Debug)]
pub struct ChatMember {
    pub id: String,
    pub name: String,
}

/// One private message, with the same key, sender, body and deadline limits as `Asked`.
#[derive(Clone, Copy, Debug)]
pub struct ChatAsked<'a> {
    pub key: &'a str,
    pub automation: &'a str,
    pub name: &'a str,
    pub team: &'a str,
    pub user: &'a str,
    pub body: &'a str,
    pub until: i64,
}

/// A message ready for the selected queue.
pub enum Request<'a> {
    Sms(Asked<'a>),
    Slack(ChatAsked<'a>),
}

/// Remaining time and current constraints for one pending message.
#[derive(Default)]
pub struct Progress {
    pub seconds: i64,
    pub offline: bool,
    pub slowed: bool,
}

/// Sends a DSP's automated texts and private messages, and says how each went.
pub trait AutomatedTexts: Send + Sync {
    /// Delivery estimates of the automation's texts still to go, by key: of those a phone already
    /// has, only the ones among `keys`. No recipient details cross this boundary.
    fn progress(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[&str],
    ) -> Result<std::collections::HashMap<String, Progress>>;

    /// Queue once, holding delivery until the platform audit commits. Call outside a
    /// transaction. Only a new request invokes the caller's platform audit write.
    fn ask_audited(
        &self,
        db: &Store,
        dsp: &str,
        request: Request<'_>,
        audit: &dyn Fn() -> Result<()>,
    ) -> Result<()>;

    /// The exact destination the SMS queue would use, or none for an invalid number.
    fn sms_destination(&self, number: &str) -> Option<String>;

    /// Whether the member can send a test DM to a workspace member they choose.
    fn may_chat(&self, c: &Context) -> bool;
    /// Usable Slack workspaces with their active members.
    fn workspaces(&self, db: &Store, dsp: &str) -> Result<Vec<ChatWorkspace>>;

    /// The phones a text may be sent from: every one the DSP has connected, of each line that
    /// is on, the earliest paired first.
    fn phones(&self, db: &Store, dsp: &str) -> Result<Vec<Phone>>;
    /// Only connected phones whose lines are fully shown and the member may use.
    /// Do not elevate hidden or beta lines for a platform owner or tester.
    fn shown_phones(&self, _db: &Store, _c: &Context) -> Result<Vec<Phone>> {
        Ok(Vec::new())
    }
    /// Why a text asked for now from the phone `from` wouldn't be handed to it yet, or none
    /// when it would. One asked for all the same waits for that phone until its `until`.
    fn unready(&self, db: &Store, dsp: &str, from: &str) -> Result<Option<Unready>>;
    /// Whether the member `c` may write a text of their own from the phone `from`, as on its
    /// line's page: one who may not sets up what an automation sends, and sends nothing by hand.
    /// No one may from a phone that isn't connected.
    fn may_text(&self, db: &Store, c: &Context, from: &str) -> Result<bool>;
    /// Asks for `request` to be sent, kept in the caller's write. The minute's upkeep hands a
    /// text to its phone, the earliest asked first, and never to another; a private message goes
    /// to the account it names alone. Returns true for a new request and false if the automation
    /// already asked for this key on that channel. Refused with `invalid_input`: a key, an
    /// automation, a phone, a workspace or an account that isn't 1 to 64 letters, digits, `_` or
    /// `-`, a name empty or over `MOST_NAME`, a body empty or over `MOST_BODY`, a number that
    /// isn't a phone number, or an `until` past or over `LONGEST_WAIT_MS` away.
    fn ask(&self, db: &Store, dsp: &str, request: Request<'_>) -> Result<bool>;
    /// How each of `keys` the automation `automation` asked for went, on either channel, in
    /// their order: one it never asked is left out. Slack accepting a private message means
    /// `Sent`.
    fn outcomes(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[String],
    ) -> Result<Vec<(String, Outcome)>>;
}

/// One of a DSP's connected phones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phone {
    pub id: String,
    /// The name the DSP gave it.
    pub name: String,
    /// Its own number.
    pub number: String,
    /// Whether it checked in lately, so would take a text now.
    pub online: bool,
}

/// A text to send.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The automation's own name for this text, to ask for it once and read how it went:
    /// another automation's same key is another text. An automation uses a key on one channel
    /// alone, since `outcomes` reads both by it.
    pub key: &'a str,
    /// The automation it's for, by the ID its feature gives it: its texts in a conversation are
    /// one sender's.
    pub automation: &'a str,
    /// The name the conversation shows it under, where a member's goes, as "Shift reminder".
    pub name: &'a str,
    /// The phone it goes from, by its ID, one of `phones`.
    pub from: &'a str,
    /// The number it goes to, as written.
    pub to: &'a str,
    pub body: &'a str,
    /// The latest it may be handed to a phone, in milliseconds since the epoch: still waiting
    /// then, it fails as too late.
    pub until: i64,
}

/// Why a phone wouldn't take a text now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unready {
    /// It isn't one of the DSP's connected phones: never was, or was removed since.
    NoPhone,
    /// It is offline, or its line is off.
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
    /// Failed, or an unconfirmed private SMS (`PRIVATE_UNCONFIRMED`). Reasons include `phones_removed` for one whose phone was removed before it went,
    /// `phones_offline` for one its phone, offline, never took by its `until` or never started,
    /// `too_late` for one its phone, online, hadn't taken by then, or the phone's own words, as
    /// "No service".
    Failed(String),
}

/// What sends the DSP's automated texts: only while Dispatch Phone is on there.
pub fn for_dsp(db: &Store, dsp: &str) -> Result<Option<&'static dyn AutomatedTexts>> {
    dispatch_core::manifest::exposes::for_dsp::<dyn AutomatedTexts>(db, dsp)
}

/// For a member choosing where to send a document. An independently enabled
/// line can offer its own phones even when Dispatch Phone itself is off.
/// The caller must use shown_phones and workspaces for the actual destinations.
pub fn for_documents(db: &Store, c: &Context) -> Result<Option<&'static dyn AutomatedTexts>> {
    let Some((feature, sender)) =
        dispatch_core::manifest::registry().exposed::<dyn AutomatedTexts>()
    else {
        return Ok(None);
    };
    let available = db.feature_enabled(&c.dsp.id, feature.switch.id)?
        || !sender.shown_phones(db, c)?.is_empty();
    Ok(available.then_some(sender))
}
