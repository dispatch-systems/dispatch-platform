//! Complete bounded reads. Cursors carry positions, never permission or a persistent snapshot.
use super::{
    changes::ChangeStore,
    dispatcher,
    model::{PAGE, Reference, WINDOW},
    people::People,
    slack::conversations,
    texts::{self, numbers::Numbers},
};
use crate::api::types::{
    ConversationMessages, ConversationWindow, Message, MessageNeighbor, MessageRange, Workday,
};
use dispatch_core::{
    Error, Result, State,
    db::Store,
    ensure,
    foundation::{clock, crypto},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) mod context;

/// The API's three request forms. A position need not still name an extant row.
pub enum Request {
    Latest,
    Anchor { place: String, leading: usize },
    Continue(String),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Position {
    anchor: Option<String>,
    leading: usize,
    revision: i64,
}

/// Selected raw rows. The two candidates contain at most WINDOW+1 each; only the selected
/// rows are hydrated. Left is descending, right ascending, and the pivot belongs to right.
pub(crate) struct Rows<T> {
    pub messages: Vec<T>,
    pub has_before: bool,
    pub has_after: bool,
}
pub(crate) fn select<T>(mut left: Vec<T>, mut right: Vec<T>, leading: usize) -> Rows<T> {
    let left_count = left.len().min(leading);
    let right_count = right.len().min(WINDOW - left_count);
    let left_count = left.len().min(WINDOW - right_count);
    let has_before = left.len() > left_count;
    let has_after = right.len() > right_count;
    left.truncate(left_count);
    left.reverse();
    left.extend(right.drain(..right_count));
    Rows {
        messages: left,
        has_before,
        has_after,
    }
}

/// One transport's read of a window: the selection as its page assembles one, the separate
/// latest observation, and whether the selection left candidates on either side.
pub(crate) struct Window {
    pub page: ConversationMessages,
    pub latest: Vec<Message>,
    pub latest_workdays: Vec<Workday>,
    pub has_before: bool,
    pub has_after: bool,
}

/// Only the window can supply a predecessor from this selection's snapshot or
/// prove that its first message starts the conversation.
pub(crate) struct OriginSelection<'a> {
    pub messages: &'a [Message],
    pub previous: Option<&'a MessageNeighbor>,
    pub starts_conversation: bool,
}
impl<'a> OriginSelection<'a> {
    pub(crate) fn preloaded(messages: &'a [Message]) -> Self {
        Self {
            messages,
            previous: None,
            starts_conversation: false,
        }
    }
}

fn same_position(selected: Option<&Message>, latest: Option<&Message>) -> bool {
    selected
        .zip(latest)
        .is_some_and(|(a, b)| a.ts == b.ts && a.id == b.id && a.at == b.at)
}

/// Reads revision, selection, latest observation, bodies and attachments in one DSP
/// transaction, of a conversation of the line `line`. Directory/route context retains its
/// existing independent owner semantics.
pub fn read(
    db: &Store,
    state: &State,
    dsp: &str,
    line: Option<&str>,
    reference: &Reference,
    request: Request,
) -> Result<ConversationWindow> {
    read_inner(db, state, dsp, line, reference, request, Origins::Omitted)
}
/// A direct reader looks up the DSP. Only the window GET already holds it under the read lock.
pub(crate) enum Origins<'a> {
    Omitted,
    Lookup,
    Admitted(&'a str),
}
impl From<Request> for (Request, Origins<'_>) {
    fn from(request: Request) -> Self {
        (request, Origins::Lookup)
    }
}
pub(crate) fn read_origins<'a>(
    db: &Store,
    state: &State,
    dsp: &str,
    line: Option<&str>,
    reference: &Reference,
    request: impl Into<(Request, Origins<'a>)>,
) -> Result<ConversationWindow> {
    let (request, origins) = request.into();
    read_inner(db, state, dsp, line, reference, request, origins)
}
fn read_inner(
    db: &Store,
    state: &State,
    dsp: &str,
    line: Option<&str>,
    reference: &Reference,
    request: Request,
    origins: Origins<'_>,
) -> Result<ConversationWindow> {
    let connection = db.dsp(dsp)?;
    connection.transaction(|| {
        // First Communications read establishes the snapshot before any message selection.
        let revision = db.communications_revision(dsp, line)?;
        dispatcher::found(db, dsp, line, reference)?;
        let binding =
            serde_json::to_string(&json!(["communications-window-v1", dsp, reference.id()]))?;
        let (position, rebased) = match request {
            Request::Latest => (
                Position {
                    anchor: None,
                    leading: 0,
                    revision,
                },
                false,
            ),
            Request::Anchor { place, leading } => (
                Position {
                    anchor: Some(place),
                    leading,
                    revision,
                },
                false,
            ),
            Request::Continue(token) => {
                let value = crypto::decrypt(&db.key, &binding, &token)
                    .map_err(|_| Error::new("invalid_input", 400))?;
                let position: Position =
                    serde_json::from_value(value).map_err(|_| Error::new("invalid_input", 400))?;
                ensure(position.revision >= 0, "invalid_input", 400)?;
                // A position ahead of this database requires an explicit bootstrap.
                // The caller must discard the token and bootstrap latest or an explicit anchor.
                ensure(
                    position.revision <= revision,
                    "communications_window_reset",
                    409,
                )?;
                let rebased = position.revision != revision;
                (position, rebased)
            }
        };
        ensure(position.leading < WINDOW, "invalid_input", 400)?;
        if let Some(anchor) = &position.anchor {
            checked(reference, anchor)?;
        } else {
            ensure(position.leading == 0, "invalid_input", 400)?;
        }
        let anchor = position
            .anchor
            .as_deref()
            .map(|place| (place, position.leading));
        let people = People::read(db, state, dsp)?;
        let numbers = match reference {
            Reference::Text(_) => Some(Numbers::read(db, dsp, line)?),
            _ => None,
        };
        let zone = match origins {
            Origins::Omitted => None,
            Origins::Lookup => Some(texts::zone(db, dsp)?),
            Origins::Admitted(name) => Some(clock::zone(name)?),
        };
        let Window {
            page,
            latest,
            latest_workdays,
            has_before,
            has_after,
        } = match reference {
            Reference::Slack(id) => conversations::window(db, &people, dsp, id, anchor)?,
            Reference::Text(id) => {
                let numbers = numbers
                    .as_ref()
                    .ok_or_else(|| Error::new("communications_origins_invariant", 500))?;
                // Only the GET holds the DSP stable across both workday reads.
                let workday_zone = match origins {
                    Origins::Admitted(_) => zone.as_ref(),
                    _ => None,
                };
                texts::reading::window(db, &people, numbers, dsp, (line, id), anchor, workday_zone)?
            }
        };
        let context = context::read(
            db,
            dsp,
            reference,
            &page.messages,
            numbers.as_ref(),
            zone.as_ref(),
            context::Probes::Edges {
                before: has_before,
                after: has_after,
            },
        )?;
        // The first position determines previous and sent_before. The last determines next.
        let latest_context = if same_position(page.messages.first(), latest.first())
            && same_position(page.messages.last(), latest.last())
        {
            context.clone()
        } else {
            // Without an anchor, both transports copy the last page from one
            // uninterrupted selection. Slack still needs the predecessor's group join.
            let probes = if anchor.is_none()
                && !has_after
                && latest.len() == PAGE
                && page.messages.len() > PAGE
            {
                match reference {
                    Reference::Slack(_) => context::Probes::Edges {
                        before: true,
                        after: false,
                    },
                    Reference::Text(_) => context::Probes::TextTail {
                        prefix: &page.messages[..page.messages.len() - PAGE],
                        has_before,
                    },
                }
            } else {
                context::ALL
            };
            context::read(
                db,
                dsp,
                reference,
                &latest,
                numbers.as_ref(),
                zone.as_ref(),
                probes,
            )?
        };
        let origins = zone
            .map(|zone| {
                super::origins::read(
                    &connection,
                    reference,
                    &zone,
                    OriginSelection {
                        messages: &page.messages,
                        previous: context.previous.as_ref(),
                        // At a text anchor's timestamp a damaged NULL id falls outside
                        // both tuple ranges. Slack splits on its non-null ts alone.
                        starts_conversation: !has_before
                            && (anchor.is_none() || matches!(reference, Reference::Slack(_))),
                    },
                    OriginSelection {
                        previous: latest_context.previous.as_ref(),
                        ..OriginSelection::preloaded(&latest)
                    },
                    &people,
                    numbers.as_ref(),
                )
            })
            .transpose()?;
        let first = page.messages.first().map(|message| message.ts.clone());
        let last = page.messages.last().map(|message| message.ts.clone());
        let token = |anchor: Option<String>, leading| -> Result<String> {
            crypto::encrypt(
                &db.key,
                &binding,
                &serde_json::to_value(Position {
                    anchor,
                    leading,
                    revision,
                })?,
            )
        };
        // Navigation overlaps by one row. Progress uses stable transport ordering, never
        // status_at, local pending sends, or the separate latest observation.
        let before = if has_before {
            Some(token(first.clone(), WINDOW - 1)?)
        } else {
            None
        };
        let after = if has_after {
            Some(token(last.clone(), 0)?)
        } else {
            None
        };
        let refresh = token(position.anchor, position.leading)?;
        Ok(ConversationWindow {
            conversation: page.conversation,
            messages: page.messages,
            latest,
            context,
            latest_context,
            latest_workdays,
            origins,
            range: MessageRange {
                revision: revision.to_string(),
                first,
                last,
                has_before,
                has_after,
                before,
                after,
                refresh,
                rebased,
            },
            today: page.today,
            working: page.working,
            elsewhere: page.elsewhere,
            workdays: page.workdays,
            limits: page.limits,
        })
    })
}

/// Refuses `value` unless a window may anchor at it, a place held more strictly than a page's
/// `before`: text places are canonical, and Slack retains all six microsecond digits. Neither
/// transport is converted through f64.
fn checked(reference: &Reference, value: &str) -> Result<()> {
    match reference {
        Reference::Slack(_) => {
            ensure(
                value.len() <= 14 + super::phone::model::ID_MOST,
                "invalid_input",
                400,
            )?;
            conversations::seen(value)?;
            ensure(
                value
                    .split_once('.')
                    .is_some_and(|(_, micros)| micros.len() == 6),
                "invalid_input",
                400,
            )
        }
        Reference::Text(_) => {
            let (at, id) = texts::reading::before(value)?;
            ensure(
                value
                    .split_once(':')
                    .is_some_and(|(digits, _)| digits.len() == 13)
                    && (0..=9_999_999_999_999).contains(&at)
                    && super::phone::model::identifier(&id),
                "invalid_input",
                400,
            )
        }
    }
}

#[cfg(test)]
#[path = "../tests/backend/windows.rs"]
mod tests;
