//! The DSP's dispatch phone, as a test says: Dispatch, (206) 555-0100, paired to the DSP each test
//! starts with. It receives a text and says how one Dispatch sent went, as its app does through
//! the phones' address, each kept by the phone side and filed in the same write; and what Dispatch
//! queued for it is read from its outbox, as its app reads it. Another feature's line beside it,
//! as a test pairs a phone to it, is the Front Desk's (`FRONT_DESK`).
use crate::backend::{
    phone::{
        model::{Direction, Status},
        storage::{DeviceStore, Line, Pairing, Reported, StatusReport, TextStore},
    },
    texts::filing,
};
use dispatch_core::{
    Error, Result, State,
    db::{Store, now},
    foundation::crypto,
    manifest::{Feature, feature, optional},
    testing,
};
use std::sync::Arc;

/// The DSP's phone's own number.
pub const NUMBER: &str = "+12065550100";
/// The stand-in for a feature whose line of the DSP's phones a test pairs beside Dispatch Phone's
/// own, `front_desk`, by its own switch: on, as every feature is, until a test switches it off.
pub(super) static FRONT_DESK: Feature = Feature {
    switch: optional("front_desk", "Front Desk", &[]),
    depends_on: &["communications"],
    ..feature("front_desk")
};

/// Pairs the DSP's phone, as its app does with a code the DSP's owner made.
pub(super) fn pair(db: &Store, dsp: &str) {
    pair_own(db, dsp, NUMBER);
}
/// Pairs a phone, `number`, to Dispatch Phone's own line, the same way: the phone's ID.
pub fn pair_own(db: &Store, dsp: &str, number: &str) -> String {
    let code = crypto::sha(number);
    db.phones_new_pairing(dsp, None, &testing::a_user(db), &code, now())
        .unwrap();
    let pairing = Pairing {
        number,
        model: "Pixel 8a",
        app_version: "1.0.0",
    };
    let key = crypto::sha(crypto::random::<32>().unwrap());
    db.phones_pair(dsp, &code, &key, &pairing, now())
        .unwrap()
        .id
}
/// Pairs a phone to another feature's line, `line`, beside the DSP's own, as its app does with a
/// code the DSP's owner made for that line: the phone's ID.
pub fn pair_to(db: &Store, dsp: &str, line: Line, number: &str) -> String {
    let code = crypto::sha(line.id);
    db.phones_new_pairing(dsp, Some(line), &testing::a_user(db), &code, now())
        .unwrap();
    let pairing = Pairing {
        number,
        model: "Pixel 8a",
        app_version: "1.0.0",
    };
    let key = crypto::sha(crypto::random::<32>().unwrap());
    db.phones_pair(dsp, &code, &key, &pairing, now())
        .unwrap()
        .id
}
/// The DSP's phone, by its ID.
pub fn paired_phone(db: &Store, dsp: &str) -> Result<String> {
    Ok(db
        .phones_devices(dsp, None)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::new("phones_none", 409))?
        .id)
}

/// The DSP's phone receives `body` from `number`, written at `at`, and reports it, as its app
/// does: the text's ID.
pub async fn texted(state: &Arc<State>, dsp: &str, number: &str, body: &str, at: i64) -> String {
    report(state, dsp, None, number, body, at).await
}
/// The phone `phone`, of whichever line, receives `body` from `number`, written at `at`, and
/// reports it, as its app does: the text's ID.
pub async fn texted_on(
    state: &Arc<State>,
    dsp: &str,
    phone: &str,
    number: &str,
    body: &str,
    at: i64,
) -> String {
    report(state, dsp, Some(phone.to_owned()), number, body, at).await
}
/// The phone `to`, else the DSP's own, receives `body` from `number`, written at `at`, and reports
/// it: the text's ID.
async fn report(
    state: &Arc<State>,
    dsp: &str,
    to: Option<String>,
    number: &str,
    body: &str,
    at: i64,
) -> String {
    let text = Reported {
        client_id: crypto::id("sms").unwrap(),
        direction: Direction::In,
        number: number.to_owned(),
        body: body.to_owned(),
        at,
        files: Vec::new(),
    };
    let at_dsp = dsp.to_owned();
    filing::changing(state, dsp, move |db| {
        let to = match to {
            Some(to) => to,
            None => paired_phone(db, &at_dsp)?,
        };
        let kept = db.phones_report(&at_dsp, &to, vec![text])?;
        let id = kept[0].id.clone();
        Ok((id.clone(), vec![id]))
    })
    .await
    .unwrap()
}
/// The DSP's phone says how the text `id` Dispatch sent went, `status`, as its app does: of the
/// attempt its outbox gave it, while it waits there; a delivery report counts from any.
pub async fn reported(state: &Arc<State>, dsp: &str, id: &str, status: Status) {
    let (at_dsp, id) = (dsp.to_owned(), id.to_owned());
    filing::changing(state, dsp, move |db| {
        let phone = paired_phone(db, &at_dsp)?;
        let attempt = db
            .phones_outbox(&at_dsp, &phone)?
            .into_iter()
            .find(|(text, _)| text.id == id)
            .map_or(0, |(_, attempt)| attempt);
        let report = StatusReport {
            id: id.clone(),
            attempt,
            status,
            at: now(),
            error: (status == Status::Failed).then(|| "No service".to_owned()),
        };
        let moved = db.phones_status(&at_dsp, &phone, &report)?;
        Ok(((), moved.then_some(id).into_iter().collect()))
    })
    .await
    .unwrap();
}
/// What waits in the DSP's phone's outbox, as its app reads it: each text's number, body and who
/// sent it, oldest first.
pub async fn sent(state: &Arc<State>, dsp: &str) -> Vec<(String, String, String)> {
    let dsp = dsp.to_owned();
    let waiting = state
        .read(move |db| db.phones_outbox(&dsp, &paired_phone(db, &dsp)?))
        .await
        .unwrap();
    waiting
        .into_iter()
        .map(|(text, _)| (text.number, text.body, text.sent_by.unwrap_or_default()))
        .collect()
}
