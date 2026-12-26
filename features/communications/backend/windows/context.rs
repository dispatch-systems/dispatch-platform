//! Compact render facts: up to three indexed one-row probes per nonempty selection. No full run,
//! local day, attachments, GIF or message body is read to answer boundary context.
use super::super::{
    model::{Direction, Reference},
    origins::{self, Place},
    texts::{self, numbers::Numbers},
};
use crate::api::types::{Message, MessageNeighbor, MessageRenderContext};
use dispatch_core::{Result, db::Store, foundation::clock};

/// A copied text tail has its own predecessor, even in a complete window.
pub(super) enum Probes<'a> {
    Edges {
        before: bool,
        after: bool,
    },
    TextTail {
        prefix: &'a [Message],
        has_before: bool,
    },
}
pub(super) const ALL: Probes<'static> = Probes::Edges {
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
    probes: Probes<'_>,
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
            match probes {
                Probes::Edges { before: false, .. } if !after => return Ok(None),
                Probes::Edges { after: false, .. } if after => return Ok(None),
                Probes::TextTail { .. } if after => return Ok(None),
                Probes::TextTail { prefix, has_before } => {
                    let row = if outgoing {
                        prefix.iter().rfind(|row| row.direction == Direction::Out)
                    } else {
                        prefix.last()
                    };
                    // A clipped prefix cannot rule out an older outgoing text.
                    if row.is_some() || !has_before {
                        return Ok(row.map(|row| MessageNeighbor {
                            id: row.id.clone(),
                            ts: row.ts.clone(),
                            at: row.at,
                            direction: row.direction,
                            sender: row.sender.as_ref().map(origins::identity),
                            group_id: None,
                            number: row.number.clone(),
                        }));
                    }
                }
                _ => {}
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
