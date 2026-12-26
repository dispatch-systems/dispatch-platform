//! Compact render facts: up to three indexed one-row probes per nonempty selection. No full run,
//! local day, attachments, GIF or message body is read to answer boundary context.
use super::super::{
    model::{Direction, Reference},
    origins::{self, Place},
    texts::{self, numbers::Numbers},
};
use crate::api::types::{Message, MessageNeighbor, MessageRenderContext};
use dispatch_core::{Result, db::Store, foundation::clock};

/// Only the selected window has known edges. A separate latest slice can have a
/// predecessor even when the window contains the whole conversation.
pub(super) struct Probes {
    pub before: bool,
    pub after: bool,
}
pub(super) const ALL: Probes = Probes {
    before: true,
    after: true,
};

/// `messages` is the selected slice, never candidate rows or local receipts. The caller owns
/// the DSP transaction and shares the same Numbers snapshot as its text message hydration.
/// `zone` is the DSP's where the caller holds it already; without one it is read here, and
/// only for a nonempty selection.
pub(super) fn read(
    db: &Store,
    dsp: &str,
    reference: &Reference,
    messages: &[Message],
    numbers: Option<&Numbers>,
    zone: Option<&jiff::tz::TimeZone>,
    probes: Probes,
) -> Result<MessageRenderContext> {
    let (Some(first), Some(last)) = (messages.first(), messages.last()) else {
        return Ok(MessageRenderContext::default());
    };
    let zone = match zone {
        Some(zone) => zone.clone(),
        None => texts::zone(db, dsp)?,
    };
    let connection = db.dsp(dsp)?;
    // Where a message stands: a text's place is the one its `ts` names.
    let probe =
        |message: &Message, after: bool, outgoing: bool| -> Result<Option<MessageNeighbor>> {
            let (at, id) = match reference {
                Reference::Slack(_) => (message.at, message.id.clone()),
                Reference::Text(_) => texts::reading::before(&message.ts)?,
            };
            // Validate both text positions even at a known edge.
            let needed = if after { probes.after } else { probes.before };
            if !needed {
                return Ok(None);
            }
            let place = Place {
                ts: &message.ts,
                at,
                id: &id,
            };
            origins::beside(&connection, reference, place, after, outgoing, numbers)
        };
    let previous = probe(first, false, false)?;
    let next = probe(last, true, false)?;
    // An outgoing predecessor is the nearest outgoing row even when it has no sender.
    // Compare local days only after finding that row in the conversation's order.
    let same_day = |row: &MessageNeighbor| clock::day(&zone, row.at) == clock::day(&zone, first.at);
    let sent_before = match &previous {
        Some(row) if row.direction == Direction::Out => {
            if same_day(row) {
                row.sender.clone()
            } else {
                None
            }
        }
        _ => probe(first, false, true)?
            .filter(same_day)
            .and_then(|row| row.sender),
    };
    Ok(MessageRenderContext {
        previous,
        next,
        sent_before,
    })
}
