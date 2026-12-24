//! Answering by text, with pictures, and sending again one that failed. An answer goes as
//! written, with nothing added, so the other party sees only the DSP's number: from the phone that
//! last texted that number, else the one seen last, one online before any offline; and is filed as
//! it's queued, with how it went, under the full name of whoever wrote it, as a Slack answer is
//! (`sent_by`). A number's conversation, and a work phone's nobody had, answer their number; a
//! driver's, the work phone they have now, as live route data says (`LiveDay::phones`), or for the two hours after the stop the one they had then
//! (`Stopped::phones`), and none while they have none. Its pictures are kept by the phone side as
//! they're added, its adder's alone until they go with it, and none of one kept should the adder's
//! access end while its bytes come. One that failed is sent again with Retry, from the phone a new
//! text would go from, or an automation's from the phone it named, only from the conversation it was written in, kept as it's queued: one filed
//! elsewhere, as with a work phone handed to another driver, never is. Either is queued, and filed,
//! in the write that checks where it goes and that the member may still send it, so no handoff,
//! stop or change of their access comes between. Each goes from a phone of its conversation's line
//! alone: Dispatch Phone's own, or another feature's.
use super::{
    filing, live_day,
    numbers::work_number,
    reading::{self, message},
    storage::TextStore,
};
use crate::{
    api::types::{CommunicationsUpload, Message, MessageGif},
    backend::{
        access::Access,
        compose::{self, checked, photo_kind},
        live,
        model::ConversationKind,
        phone::{
            self, files,
            model::{Added, By, Outgoing},
            outbox,
        },
        storage::DOMAIN,
    },
};
use dispatch_core::{
    Changes, Error, Result, State,
    accounts::Context,
    db::{Store, now},
    ensure,
    server::http::upload::Upload,
};
use std::sync::Arc;

/// Sends what the member `c` wrote in the conversation by text `id` of `access`'s line, with the
/// pictures they added for it, or a GIF in their place (`adding`), to where a text written there
/// goes as it's queued, from a phone of that line, while they may still use it: the text, as kept.
pub async fn send(
    state: &Arc<State>,
    c: &Context,
    access: Access,
    id: &str,
    written: &str,
    (photos, gif): (&[String], Option<&MessageGif>),
) -> Result<Message> {
    let body = checked(written, photos, gif.is_some(), compose::TEXT)?.to_owned();
    let (asked, at, files, gif) = (c.clone(), id.to_owned(), photos.to_vec(), gif.cloned());
    let (line, from) = (access.line, access.line.map(str::to_owned));
    let (sent, device) = filing::changing(state, &c.dsp.id, move |db| {
        let c = access.revalidate(db, &asked)?;
        let outgoing = Outgoing {
            to: recipient(db, &c.dsp.id, from.as_deref(), &at)?,
            body,
            files,
            gif,
            by: By::Member(c.acting.id.clone()),
            line: from,
        };
        let sent = outbox::send(db, &c.dsp.id, &outgoing, now())?;
        db.queued_communications_text(&c.dsp.id, &sent.id, &at)?;
        Ok(((sent.id.clone(), sent.phone), vec![sent.id]))
    })
    .await?;
    phone::live::queued_for(state, &c.dsp.id, Some(&device));
    live::stopped(state, &c.dsp.id, line, id, &c.acting.id);
    let (shared, dsp, line) = (state.clone(), c.dsp.id.clone(), line.map(str::to_owned));
    state
        .read(move |db| message(db, &shared, &dsp, line.as_deref(), &sent))
        .await
}

/// Where a text written in the conversation `id` of the line `line` goes: a number's own number, or
/// a work phone's nobody had; for a driver's, the work phone they have now
/// (`live_day::phones_now`), refused while they have none.
fn recipient(db: &Store, dsp: &str, line: Option<&str>, id: &str) -> Result<String> {
    let conversation = reading::found(db, dsp, line, id)?;
    let phone = match (&conversation.driver, conversation.kind) {
        (Some((source, driver)), _) => live_day::phones_now(db, dsp, source)?.remove(driver),
        (None, ConversationKind::Slack) => None,
        (None, _) => {
            return conversation
                .number
                .ok_or_else(|| Error::new("invalid_input", 400));
        }
    };
    phone
        .map(|phone| work_number(&phone))
        .ok_or_else(|| Error::new("communications_no_work_phone", 409))
}

/// Refuses the text `text` unless it's the conversation `id`'s, of the line `line`, still the one
/// it was queued in, and goes where a text written there now would: not to a work phone its driver
/// no longer has, which may be another's since.
fn goes_now(db: &Store, dsp: &str, line: Option<&str>, id: &str, text: &str) -> Result<()> {
    let text = db
        .communications_text(dsp, text)?
        .filter(|text| text.conversation.as_deref() == Some(id))
        .ok_or_else(|| Error::new("communications_message_not_found", 404))?;
    ensure(!text.moved(), "communications_text_moved", 409)?;
    ensure(
        recipient(db, dsp, line, id)? == text.number,
        "communications_work_phone_changed",
        409,
    )
}

/// Sends again the text `text`, which Dispatch sent in the conversation `id` of `access`'s line and
/// failed, while it goes where a text written now would, and the member may still send it, checked
/// in the write that queues it, from a phone of its own line. The text, as kept.
pub async fn retry(
    state: &Arc<State>,
    c: &Context,
    access: Access,
    id: &str,
    text: &str,
) -> Result<Message> {
    let (asked, at, wanted) = (c.clone(), id.to_owned(), text.to_owned());
    let (line, from) = (access.line, access.line.map(str::to_owned));
    let (sent, device) = filing::changing(state, &c.dsp.id, move |db| {
        let c = access.revalidate(db, &asked)?;
        goes_now(db, &c.dsp.id, from.as_deref(), &at, &wanted)?;
        let sent = outbox::retry(db, &c.dsp.id, &wanted, now())?;
        Ok(((sent.id.clone(), sent.phone), vec![sent.id]))
    })
    .await?;
    phone::live::queued_for(state, &c.dsp.id, Some(&device));
    let (shared, dsp, line) = (state.clone(), c.dsp.id.clone(), line.map(str::to_owned));
    state
        .read(move |db| message(db, &shared, &dsp, line.as_deref(), &sent))
        .await
}

/// Keeps a picture the member `c` adds for a text not sent yet, named `name`, of the kind `mime`,
/// as the page reads it, on `access`'s line. One that isn't a photo a text carries is refused, by
/// its kind. Their access is checked again in the write that keeps it, once its bytes are in, as
/// Slack's photos' is: one whose access ended meanwhile keeps none of it.
pub async fn upload(
    state: &Arc<State>,
    c: &Context,
    access: Access,
    name: &str,
    mime: &str,
    photo: Upload,
) -> Result<CommunicationsUpload> {
    ensure(photo_kind(mime).is_some(), "communications_photo_kind", 415)?;
    let arrived = files::receive(state, &c.dsp.id, photo).await?;
    let asked = c.clone();
    let added = Added {
        by: c.acting.id.clone(),
        name: name.to_owned(),
        mime: mime.to_owned(),
    };
    let kept = state
        .write(Changes::Domain(c.dsp.id.clone(), DOMAIN), move |db| {
            let c = access.revalidate(db, &asked)?;
            files::keep_added(db, &c.dsp.id, added, &arrived)
        })
        .await?;
    Ok(CommunicationsUpload {
        id: kept.id,
        name: kept.name,
        mime: kept.mime,
        size: kept.size,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/texts/reply.rs"]
mod tests;
