//! What texting keeps, as its storage reads and writes it: each conversation by text, each text
//! filed in one with its pictures and how one Dispatch sent went, where a text is filed
//! (`Filed`), and the latest day live route data held (`LiveKept`).
use crate::api::types::MessageGif;
use crate::backend::{
    gifs,
    model::{ConversationKind, ConversationState, Direction},
    phone::model::File,
};
use dispatch_core::{
    Result,
    db::{FromRow, Row},
    text_enum,
};

text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/communications/api/generated/"))]
    /// How a text Dispatch sent went: waiting on the phone to send it, sent, delivered, or
    /// failed.
    pub enum TextStatus {
        Waiting => "waiting",
        Sent => "sent",
        Delivered => "delivered",
        Failed => "failed",
    }
}

/// A conversation by text, as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextConversation {
    pub id: String,
    pub kind: ConversationKind,
    /// For a driver's, the source of their ID and the ID.
    pub driver: Option<(String, String)>,
    /// For a number's, its number; for a work phone's nobody had, the phone's.
    pub number: Option<String>,
    pub state: ConversationState,
    pub waiting_since: Option<i64>,
    pub last_at: Option<i64>,
    /// The line whose phones its texts went through, by its feature's name: none for Dispatch
    /// Phone's own. Another line's is always a number's.
    pub line: Option<String>,
}
impl FromRow for TextConversation {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            kind: row.get("kind")?,
            driver: match (row.get("source")?, row.get("driver_id")?) {
                (Some(source), Some(id)) => Some((source, id)),
                _ => None,
            },
            number: row.get("number")?,
            state: row.get("state")?,
            waiting_since: row.get("waiting_since")?,
            last_at: row.get("last_at")?,
            line: row.get("line")?,
        })
    }
}

/// A text, as kept: the phone side's row of it, with what filing keeps beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The phone side's ID of it.
    pub id: String,
    /// The conversation it's filed in: none while it waits to be (`filing`).
    pub conversation: Option<String>,
    /// The DSP's phone it went through.
    pub phone: String,
    pub direction: Direction,
    /// The other party's number.
    pub number: String,
    pub body: String,
    pub at: i64,
    /// Who at the DSP sent it, for one Dispatch sent that someone did, or the automation it was
    /// sent for (`automation`), by the ID its feature gave it, and the name either is shown by.
    pub sent_by: Option<String>,
    pub automation: Option<String>,
    pub sender_name: Option<String>,
    /// How one Dispatch sent went, and why it failed.
    pub status: Option<TextStatus>,
    pub error: Option<String>,
    /// Its pictures and files, as the phone side keeps them.
    pub files: Vec<File>,
    /// The GIF one Dispatch sent carries in place of pictures, if any.
    pub gif: Option<MessageGif>,
    /// The conversation one Dispatch sent was written in, as it was queued: none for one queued
    /// before Communications kept it (migration 17).
    pub queued_in: Option<String>,
}
impl Text {
    /// Whether it's filed in another conversation than the one it was queued in.
    pub fn moved(&self) -> bool {
        self.queued_in
            .as_ref()
            .is_some_and(|queued| self.conversation.as_ref() != Some(queued))
    }
}
/// A text from its row, its files read after (`files` empty).
impl FromRow for Text {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let automation: Option<String> = row.get("automation")?;
        let status: Option<TextStatus> = row.get("status")?;
        let private =
            automation.as_deref() == Some(dispatch_communications_contract::PRIVATE_DOCUMENT);
        Ok(Self {
            id: row.get("id")?,
            conversation: row.get("conversation_id")?,
            phone: row.get("device_id")?,
            direction: row.get("direction")?,
            number: row.get("number")?,
            body: row.get("body")?,
            at: row.get("at")?,
            sent_by: row.get("sent_by")?,
            automation,
            sender_name: row.get("sender_name")?,
            status: status.or(private.then_some(TextStatus::Waiting)),
            error: row.get("error")?,
            files: Vec::new(),
            gif: gifs::of_column(row.get("gif")?)?,
            queued_in: row.get("queued_in")?,
        })
    }
}

/// A text waiting to be filed, as placing it reads it: its number, when it was written, who at the
/// DSP sent it, for one Dispatch sent, and the line of the phone it went through, none for Dispatch
/// Phone's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfiled {
    pub id: String,
    pub number: String,
    pub at: i64,
    pub sent_by: Option<String>,
    pub line: Option<String>,
}
impl FromRow for Unfiled {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            number: row.get("number")?,
            at: row.get("at")?,
            sent_by: row.get("sent_by")?,
            line: row.get("line")?,
        })
    }
}

/// A live day's bounds and whether the pages heard the work conversations stop waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveKept {
    /// YYYY-MM-DD in the DSP's own time.
    pub day: String,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub over: bool,
}
impl FromRow for LiveKept {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            day: row.get("day")?,
            started_at: row.get("started_at")?,
            ended_at: row.get("ended_at")?,
            over: row.get("over")?,
        })
    }
}

/// Where a text is filed: under the driver whose latest work phone it was the day it was written,
/// by their ID of a source; under a work phone nobody had then; or under its number.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Filed {
    Driver { source: String, id: String },
    WorkPhone(String),
    Number(String),
}
