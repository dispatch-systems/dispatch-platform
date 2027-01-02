//! A notice can have one outstanding invitation. Resend preserves it. Replacement,
//! paper, edits and a response all close it, including sessions opened before closure.
mod delivery;
pub(crate) mod employee;

use super::{logged, writeups};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    db::{Db, Store, iso, n, s},
    ensure,
    foundation::{crypto, validate as v},
    server::http::input::Reply,
};
use rusqlite::params;
use serde_json::{Value, json};

pub(crate) fn download(bytes: Vec<u8>) -> Reply {
    Reply::download(
        "application/pdf",
        "Corrective Action Notice.pdf",
        Some(bytes.len() as u64),
        bytes.into(),
    )
}

pub(crate) fn panel(store: &Store, state: &State, c: &Context, id: &str) -> Result<Value> {
    let db = store.dsp(&c.dsp.id)?;
    let notice = writeups::one(&db, id)?;
    let destinations = if notice.row.signed_on.is_some() && !notice.row.electronic {
        Vec::new()
    } else {
        delivery::choices(store, state, c, &notice.row.person)?
    };
    let active = db.one(
        "SELECT destination,channel,viewed_at viewed FROM conduct_links WHERE writeup_id=?",
        [id],
    )?;
    let mut events=db.all("SELECT seq,action,at,actor,channel,destination,delivery,comments FROM conduct_activity WHERE writeup_id=? ORDER BY seq DESC LIMIT 100",[id])?;
    let version = events.first().map_or(0, |row| n(row, "seq"));
    delivery::outcomes(store, &c.dsp.id, &mut events)?;
    for event in &mut events {
        if let Some(d) = destinations
            .iter()
            .find(|d| d.id == s(event, "destination"))
        {
            event["sender"] = json!(d.sender);
            event["recipient"] = json!(d.label);
        }
        event.as_object_mut().unwrap().remove("delivery");
        event.as_object_mut().unwrap().remove("destination");
    }
    Ok(
        json!({"revision":notice.row.revision,"active":active,"version":version,"choices":destinations,"events":events}),
    )
}

pub(crate) fn close(db: &Db, c: &Context, id: &str, action: &str) -> Result<()> {
    db.exec("INSERT INTO conduct_activity(writeup_id,revision,action,at,actor,actor_id,channel,destination) \
        SELECT writeup_id,revision,?,?,?,?,channel,destination FROM conduct_links WHERE writeup_id=?",
        params![action,iso(),c.acting.name(),c.acting.id,id])?;
    db.exec("DELETE FROM conduct_links WHERE writeup_id=?", [id])?;
    Ok(())
}

fn new_secret() -> Result<Value> {
    let pin = u32::from_le_bytes(crypto::random()?) % 10_000;
    Ok(json!({"pin":format!("{pin:04}"),"link":crypto::token()?}))
}
fn binding(dsp: &str, id: &str) -> String {
    format!("conduct:invite:{dsp}:{id}")
}

pub(crate) fn send(
    store: &Store,
    state: &State,
    c: &Context,
    id: &str,
    body: &Value,
) -> Result<()> {
    v::fields(
        body,
        &["revision", "version", "action", "destination", "request"],
    )?;
    let revision = v::integer(body, "revision", 1, i64::MAX)?;
    let version = v::integer(body, "version", 0, i64::MAX)?;
    let action = v::choice(
        body,
        "action",
        &["send", "resend", "replace", "revoke", "paper"],
    )?;
    let selected = v::text(body, "destination", 0, 64)?;
    let request = v::text(body, "request", 16, 100)?;
    let payload = format!("{version}:{action}:{selected}");
    let operation = super::requests::Operation {
        request: Some(request),
        kind: "electronic",
        writeup: id,
        revision,
        payload: &payload,
    };
    let dsp = &c.dsp.id;
    let db = store.dsp(dsp)?;
    logged(store, &db, || {
        if operation.previous(&db, c)?.is_some() {
            return Ok(());
        }
        let w = writeups::one(&db, id)?;
        ensure(
            w.row.revision == revision
                && db.count(
                    "SELECT COALESCE(MAX(seq),0) FROM conduct_activity WHERE writeup_id=?",
                    [id],
                )? == version,
            "conduct_writeup_changed",
            409,
        )?;
        ensure(
            w.row.signed_on.is_none() || w.row.electronic,
            "conduct_writeup_signed",
            409,
        )?;
        let active = db.one(
            "SELECT destination,secret FROM conduct_links WHERE writeup_id=?",
            [id],
        )?;
        ensure(
            (action == "send") == active.is_none(),
            "conduct_writeup_changed",
            409,
        )?;
        if matches!(action, "revoke" | "paper") {
            ensure(action != "paper" || !w.row.electronic, "invalid_input", 400)?;
            close(
                &db,
                c,
                id,
                if action == "paper" {
                    "Switched to paper"
                } else {
                    "Revoked"
                },
            )?;
            return operation.record(&db, c, revision);
        }
        let destination = delivery::choices(store, state, c, &w.row.person)?
            .into_iter()
            .find(|d| d.id == selected)
            .ok_or_else(delivery::unavailable)?;
        let bind = binding(dsp, id);
        let copy = w.row.electronic;
        let secret = if action == "resend" {
            let current = active.as_ref().ok_or_else(delivery::unavailable)?;
            ensure(
                selected == s(current, "destination"),
                "conduct_unavailable",
                409,
            )?;
            crypto::decrypt(&store.key, &bind, s(current, "secret"))?
        } else {
            if action == "replace" {
                close(&db, c, id, "Replaced")?;
            }
            let secret = new_secret()?;
            db.exec("INSERT INTO conduct_links(writeup_id,digest,secret,revision,copy_only,destination,channel) VALUES (?,?,?,?,?,?,?)",
                params![id,crypto::sha(s(&secret,"link")),crypto::encrypt(&store.key,&bind,&secret)?,revision,copy,selected,destination.channel])?;
            secret
        };
        let delivery = delivery::queue(store, c, &destination, &secret, copy)?;
        let event = match (action, copy) {
            ("resend", true) => "Copy resent",
            ("resend", false) => "Request resent",
            (_, true) => "Copy requested",
            (_, false) => "Signature requested",
        };
        db.exec("INSERT INTO conduct_activity(writeup_id,revision,action,at,actor,actor_id,channel,destination,delivery) VALUES (?,?,?,?,?,?,?,?,?)",
            params![id,revision,event,iso(),c.acting.name(),c.acting.id,destination.channel,selected,delivery])?;
        operation.record(&db, c, revision)
    })
}

fn closed() -> Error {
    Error::new("conduct_link_closed", 410)
}

#[cfg(test)]
#[path = "../../tests/backend/electronic.rs"]
mod tests;
