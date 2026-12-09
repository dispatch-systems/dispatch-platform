//! What a conversation of either kind is answered with: the conversation, whom it's with, its
//! messages, whom it's with's other conversations, the profile beside it, whom the DSP can
//! message, and a photo added for a message.
use super::{
    ConversationKind, ConversationState, Direction, FileStatus, Group, Pace, TextStatus, Workday,
};
use dispatch_core::manifest::people::{PersonRole, PersonTitle};
use serde::{Deserialize, Serialize};

/// A conversation: a direct message with a member of one of the DSP's Slack workspaces, or texts
/// with a number, or with whichever of the DSP's work phones a driver had.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub kind: ConversationKind,
    /// The workspace it's in, for a Slack one.
    pub team_id: Option<String>,
    /// The number it texts: a number's own, a work phone's nobody had, or for a driver's, the
    /// work phone last texted with.
    pub number: Option<String>,
    /// For a driver's work conversation, their ID of the source naming who had the DSP's work
    /// phones.
    pub driver_id: Option<String>,
    /// Whether its number is one the DSP saved a name for.
    pub contact: bool,
    /// Whether its number is one someone at the DSP added to the person it's with, who can take
    /// it off them again.
    pub added: bool,
    /// Whether its number is blocked: it isn't listed or counted.
    pub blocked: bool,
    /// Who it's with.
    pub with: Correspondent,
    pub state: ConversationState,
    /// Since when it waits on an answer.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub waiting_since: Option<i64>,
    /// When its latest message was written; none before its first.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub last_at: Option<i64>,
    /// Its latest message, if it has one.
    pub last: Option<Message>,
    /// The letters of its name that matched what was searched, as runs of the name's UTF-16
    /// code units: start and end. None unless searched.
    pub matched: Vec<(u32, u32)>,
    /// The group it's listed under, as its row stands for it: the one the DSP last wrote to
    /// them in, while all it waits on answers a message to a group.
    pub group_id: Option<String>,
}

/// Whom a conversation is with: a member of a workspace by their account there, or someone texting;
/// and the person Driver Match knows them as, if it does.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Correspondent {
    /// Their ID in the workspace, for a member of one.
    pub user_id: Option<String>,
    /// The name Driver Match shows them by, else the one their Slack profile gives them, or
    /// the name the DSP saved for their number, or their number.
    pub name: String,
    /// Their person's code, which their profile and photo go by.
    pub code: Option<String>,
    pub role: Option<PersonRole>,
    pub title: Option<PersonTitle>,
    /// Their photo's version, for `/api/dsp/people/{code}/photo`.
    pub photo: Option<String>,
}

/// A message in a conversation, or a text.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    /// Its place among the conversation's messages, as `before` reads it: its ID in Slack, or
    /// for a text when it was written, thirteen digits, and its ID (`<at>:<id>`).
    pub ts: String,
    pub direction: Direction,
    pub text: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: i64,
    /// When it was last edited in Slack: only its latest text is kept.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub edited_at: Option<i64>,
    /// Whether it was written in a thread of the direct message.
    pub in_thread: bool,
    /// Who at the DSP sent it; none for the member's own.
    pub sender: Option<Sender>,
    pub files: Vec<MessageFile>,
    /// A GIF of KLIPY's it carries in place of photos, shown from KLIPY.
    pub gif: Option<MessageGif>,
    /// The group it went to, for one the DSP sent a group.
    pub group: Option<MessageGroup>,
    /// How a text Dispatch sent went.
    pub status: Option<TextStatus>,
    /// Why a text Dispatch sent failed, while it has: the server's code, `phones_offline` or
    /// `phones_removed`, or the phone's own words for it, as `expired` or "No service", at most
    /// 500 characters as the phone side keeps it. None when it didn't say.
    pub error: Option<String>,
    /// The other party's number, for a text: in a driver's conversation, the work phone it went
    /// through.
    pub number: Option<String>,
    /// Whether a text Dispatch sent was queued in another conversation than this, as a work phone
    /// handed to another driver takes its day's texts with it: it isn't sent again from here.
    pub moved: bool,
}

/// The group a message went to: its ID and name.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageGroup {
    pub id: String,
    pub name: String,
}

/// Someone at the DSP who sent a message: by the name it went out under, their account, and
/// the person Driver Match knows them as, by their email address, if it does. A text sent from the
/// phone itself is the phone's, under its name, by no account but the phone's ID; one an automation
/// sent is the automation's, under its name, by the ID its feature gave it.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Sender {
    pub user_id: Option<String>,
    /// The DSP's phone that sent it from its own messaging app, for such a text.
    pub phone_id: Option<String>,
    /// The automation that sent it, for such a text.
    pub automation_id: Option<String>,
    pub name: String,
    pub code: Option<String>,
    pub photo: Option<String>,
}

/// `POST /api/dsp/communications/conversations/{id}/messages`: the message sent, and the
/// conversation it's in now, as it is: by text, another than the one written in once the number it
/// went to changed hands as it went, which the page follows.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct SentMessage {
    pub conversation: Conversation,
    pub message: Message,
}

/// A photo or file attached to a message, which `files/{id}` serves once it's kept: at
/// `files/{id}?v={version}`, the browser keeps it. A text's video kept on its phone has a picture
/// of its first frame at `files/{id}/preview` once `preview`.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: i64,
    pub status: FileStatus,
    /// The version of its bytes, once it's kept.
    pub version: Option<String>,
    /// Whether the picture of its first frame is kept, for a text's video kept on its phone.
    pub preview: bool,
}

/// A GIF of KLIPY's: its `slug`, its `title`, and the sizes it comes in, each a GIF at KLIPY's
/// address. Dispatch keeps only these, never the GIF: the page shows it from KLIPY, and a phone
/// fetches it from there as it sends the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageGif {
    pub slug: String,
    pub title: String,
    pub versions: Vec<GifVersion>,
}

/// One size of a GIF: at `url`, `width` by `height` pixels, `size` bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct GifVersion {
    pub url: String,
    pub width: u32,
    pub height: u32,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
}

/// `GET /api/dsp/communications/gifs`: where the page searches KLIPY's GIFs, straight from the
/// browser, as KLIPY's terms have it: KLIPY's API with the server's key, or in fixture mode the
/// server's stand-in; its content filter; and the member's anonymous ID there.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct GifSearch {
    pub address: String,
    pub filter: String,
    pub customer: String,
}

/// `GET /api/dsp/communications/conversations`: the fifty conversations found by name closest
/// to it, the closest first, or the answered ones before `before`, in every workspace or one, or
/// of the numbers that text the DSP (`kind=number`).
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Conversations {
    pub conversations: Vec<Conversation>,
    /// The groups among the answered conversations; none for a search.
    pub groups: Vec<Group>,
    /// Whether older answered conversations and groups are left to read; never for a search.
    pub more: bool,
}

/// `GET /api/dsp/communications/conversations/{id}`: a conversation and its latest messages,
/// or those before the message `before`, by its `ts`, in the order written.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessages {
    pub conversation: Conversation,
    pub messages: Vec<Message>,
    /// Whether older messages are left to read.
    pub more: bool,
    /// For a driver's work conversation, their route today and the work phone they hold now, as
    /// live route data holds them, while it holds today. For one with someone's own number or in
    /// Slack, the route they drive today, as their profile reads it, whose van its head shows.
    pub today: Option<Today>,
    /// Whether whom it's with is working: on a route as live route data holds today. Their
    /// profile opens only then.
    pub working: bool,
    /// Whom it's with's conversation of each kind, this one too, while they have two or more:
    /// work, by text from their number, and Slack.
    pub elsewhere: Vec<Elsewhere>,
    /// For a driver's work conversation, the route and van of each day its messages were written.
    pub workdays: Vec<Workday>,
    /// What a message written in it may carry.
    pub limits: ComposeLimits,
}

/// A complete replacement of one bounded window and an independent latest-50 observation.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct ConversationWindow {
    pub conversation: Conversation,
    pub messages: Vec<Message>,
    pub latest: Vec<Message>,
    /// Compact neighbors and same-local-day outgoing identity for `messages`.
    pub context: MessageRenderContext,
    /// Matching render context for `latest`, usable as an immediate closed-cache tail seed.
    pub latest_context: MessageRenderContext,
    pub latest_workdays: Vec<Workday>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub origins: Option<WindowOrigins>,
    pub range: MessageRange,
    pub today: Option<Today>,
    pub working: bool,
    pub elsewhere: Vec<Elsewhere>,
    pub workdays: Vec<Workday>,
    pub limits: ComposeLimits,
}

/// Only the identity compared by writer/sameSender: no photo, directory code or message body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageSenderIdentity {
    pub user_id: Option<String>,
    pub phone_id: Option<String>,
    pub automation_id: Option<String>,
    /// sameSender compares the displayed name as well as the IDs.
    pub name: String,
}

/// An adjacent persisted row, exclusively for run/day/phone-switch comparisons. Never a body,
/// cursor, reply observation or status. group_id matches the visible Message.group, not an
/// incoming Slack row's stored group attribution or a deleted group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageNeighbor {
    pub id: String,
    pub ts: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: i64,
    pub direction: Direction,
    pub sender: Option<MessageSenderIdentity>,
    pub group_id: Option<String>,
    pub number: Option<String>,
}

/// Context belongs only to its accompanying selection and replaces atomically with it.
#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageRenderContext {
    /// Immediate predecessor/successor by full place, even across a local-day boundary.
    pub previous: Option<MessageNeighbor>,
    pub next: Option<MessageNeighbor>,
    /// Nearest outgoing sender strictly before the first row, only on that DSP-local day;
    /// incoming rows and ten-minute pauses do not reset it. No previous-day sender leaks in.
    pub sent_before: Option<MessageSenderIdentity>,
}

/// Continuations are authenticated positions scoped to this DSP and conversation. Each read
/// is a new database snapshot; a changed revision explicitly rebases the whole answer.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct MessageRange {
    /// Decimal i64, opaque to JS arithmetic. Covers Communications data, not route/directory data.
    pub revision: String,
    pub first: Option<String>,
    pub last: Option<String>,
    pub has_before: bool,
    pub has_after: bool,
    pub before: Option<String>,
    pub after: Option<String>,
    /// Repeat the original latest/anchor intent against current persisted data.
    pub refresh: String,
    pub rebased: bool,
}

/// What one message may carry: the most characters its text may have, how many photos, the most
/// bytes each may be, and their kinds.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct ComposeLimits {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub text: usize,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub photos: usize,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub largest: u64,
    pub kinds: Vec<String>,
}

/// One of a person's conversations of a kind, which the page goes to: its ID once they have one,
/// whether it waits, and what starts one: the number to text, or their account in a workspace.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Elsewhere {
    pub kind: ConversationKind,
    pub conversation_id: Option<String>,
    pub waiting: bool,
    /// For a work one, the work phone they have now, if any; for a number's, the number.
    pub number: Option<String>,
    /// For a work one, their ID of the source naming who had the DSP's work phones.
    pub driver_id: Option<String>,
    /// For a Slack one, the workspace and their ID in it.
    pub team_id: Option<String>,
    pub user_id: Option<String>,
    /// For a work one of a driver who doesn't work today, that it isn't shown: kept so an update to
    /// it, as their work phone given out, reads again what's read with it.
    pub hidden: bool,
}

/// `GET /api/dsp/communications/conversations/{id}/profile`: what the profile beside a
/// conversation shows of whom it's with, besides the name, role and photo the conversation has,
/// and the route today its read has: how to reach them. Each is left out when the feature that
/// would know it is off for the DSP, or knows none.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Their phone numbers as Driver Match has them, their default first: the one a call and their
    /// conversation by text go to.
    pub phones: Vec<String>,
    /// Their email address, the first Driver Match has from their sources.
    pub email: Option<String>,
    /// The name of the workspace the conversation is in, while the DSP has it.
    pub slack: Option<String>,
}

/// Someone's route today: its code, what the DSP calls its van, when its wave starts, how many
/// stops it has in all and how many are done, and how it keeps up; and the work phone they have
/// now, while live route data holds today.
#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Today {
    pub route: Option<String>,
    pub van: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub wave_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub stops: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub stops_done: Option<i64>,
    pub pace: Option<Pace>,
    /// As texts write it.
    pub phone: Option<String>,
}

/// `GET /api/dsp/communications/contacts`: the members of the DSP's workspaces, or of one of
/// them, by name, or those like what was searched, the closest first.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Contacts {
    pub contacts: Vec<Contact>,
}

/// A member of one of the DSP's workspaces someone at the DSP can message.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub team_id: String,
    pub person: Correspondent,
    /// Their conversation, if they have one.
    pub conversation_id: Option<String>,
    /// Since when their conversation waits on an answer, as `Conversation`'s.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub waiting_since: Option<i64>,
    /// When their conversation's latest message was written, as `Conversation`'s.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub last_at: Option<i64>,
    /// The letters of their name that matched what was searched, as `Conversation`'s.
    pub matched: Vec<(u32, u32)>,
}

/// `POST /api/dsp/communications/uploads`, or `…/texts/uploads` for a text: a photo added for a
/// message not sent yet.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct CommunicationsUpload {
    pub id: String,
    pub name: String,
    pub mime: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: i64,
}

/// Opt-in version 1. `ready=false` is a capability state, never an empty-history answer.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct WindowOrigins {
    pub version: u8,
    pub algorithm: String,
    pub time_zone: String,
    pub ready: bool,
    pub selected: Option<SelectionOrigins>,
    pub latest: Option<SelectionOrigins>,
}
/// Only the first run and contiguous date segment can have a missing prefix in a selection.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct SelectionOrigins {
    pub origin: RunOrigin,
    pub before_origin: Option<MessageNeighbor>,
    /// First sender of the latest earlier sender-bearing RUN in this date segment.
    pub sent_before_origin: Option<MessageSenderIdentity>,
    pub first_day: DayOrigin,
}
/// Real origin metadata and current sender/group projections. Never a message, cursor, receipt
/// or reply observation: it deliberately carries no body/files/GIF/status/thread/moved fields.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct RunOrigin {
    pub id: String,
    pub ts: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: i64,
    pub direction: Direction,
    pub sender: Option<Sender>,
    pub group: Option<MessageGroup>,
    pub number: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/communications/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct DayOrigin {
    pub id: String,
    pub ts: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub at: i64,
    pub number: Option<String>,
}
