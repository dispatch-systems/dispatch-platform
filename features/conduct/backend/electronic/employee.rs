//! No account, person or writeup lookup from user-supplied IDs. All access is
//! scoped to the DSP of the request host. The PIN unlocks only this revision.
use super::{binding, closed, download};
use crate::backend::{copies, pdf, writeups};
use dispatch_core::{
    Error, Result,
    accounts::api::types::Dsp,
    db::{Db, Store, flag, iso, n, now, s},
    ensure,
    foundation::{clock, config::Site, crypto, validate as v},
    server::http::input::Reply,
};
use rusqlite::params;
use serde_json::{Value, json};

const WINDOW: i64 = 900_000;

pub(crate) fn tenant(store: &Store, site: &Site) -> Result<Dsp> {
    let Site::Dsp(code) = site else {
        return Err(closed());
    };
    let dsp = store.dsp_at(code)?.ok_or_else(closed)?;
    ensure(
        store.serves(&dsp) && store.feature_enabled(&dsp.id, "conduct")?,
        "conduct_link_closed",
        410,
    )?;
    Ok(dsp)
}

// Short-lived credentials are returned in the response body, kept in memory,
// and accepted only for their purpose. The invitation itself never expires.
fn issue(store: &Store, dsp: &str, purpose: &str, subject: &str, until: i64) -> String {
    let payload = format!("{subject}.{until}");
    let mac = crypto::sign(&store.key, &format!("conduct:{dsp}:{purpose}:{payload}"));
    format!("{payload}.{mac}")
}
fn check<'a>(store: &Store, dsp: &str, purpose: &str, token: &'a str) -> Result<&'a str> {
    let (payload, mac) = token.rsplit_once('.').ok_or_else(closed)?;
    let signature = crypto::sign(&store.key, &format!("conduct:{dsp}:{purpose}:{payload}"));
    ensure(crypto::equal(mac, &signature), "conduct_link_closed", 410)?;
    let (subject, until) = payload.rsplit_once('.').ok_or_else(closed)?;
    ensure(
        until.parse::<i64>().is_ok_and(|end| end > now()),
        "conduct_session_expired",
        410,
    )?;
    Ok(subject)
}

fn active(db: &Db, digest: &str) -> Result<Value> {
    db.one(
        "SELECT l.* FROM conduct_links l JOIN conduct_writeups w ON w.id=l.writeup_id \
            AND w.revision=l.revision WHERE l.digest=?",
        [digest],
    )?
    .ok_or_else(closed)
}

fn receipt(store: &Store, dsp: &str, id: &str, expires: i64) -> Value {
    json!({"receipt":issue(store,dsp,"copy",id,expires),"expires":expires})
}

pub(crate) fn open(store: &Store, dsp: &Dsp, body: &Value) -> Result<Value> {
    v::fields(body, &["link", "pin"])?;
    let pin = v::text(body, "pin", 4, 4)?;
    ensure(
        pin.bytes().all(|b| b.is_ascii_digit()),
        "invalid_input",
        400,
    )?;
    let digest = crypto::sha(v::text(body, "link", 43, 43)?);
    let db = store.dsp(&dsp.id)?;
    // Commit a wrong attempt before returning the error to the caller.
    db.transaction(|| unlock(store, &db, dsp, &digest, pin))?
}

fn unlock(store: &Store, db: &Db, dsp: &Dsp, digest: &str, pin: &str) -> Result<Result<Value>> {
    let invite = active(db, digest)?;
    let id = s(&invite, "writeup_id");
    let time = now();
    ensure(
        n(&invite, "locked_until") <= time,
        "conduct_pin_locked",
        429,
    )?;
    let secret = crypto::decrypt(&store.key, &binding(&dsp.id, id), s(&invite, "secret"))?;
    if !crypto::equal(pin, s(&secret, "pin")) {
        let attempts = n(&invite, "attempts") + 1;
        let locked = attempts >= 5;
        db.exec(
            "UPDATE conduct_links SET attempts=?,locked_until=? WHERE digest=?",
            params![
                if locked { 0 } else { attempts },
                if locked { time + 60_000 } else { 0 },
                digest
            ],
        )?;
        return Ok(Err(if locked {
            Error::new("conduct_pin_locked", 429)
        } else {
            Error::new("conduct_pin_wrong", 400)
        }));
    }
    let copy = flag(&invite, "copy_only");
    let at = iso();
    if invite["viewed_at"].is_null() {
        db.exec("INSERT INTO conduct_activity(writeup_id,revision,action,at,channel,destination) \
                SELECT writeup_id,revision,?,?,channel,destination FROM conduct_links WHERE digest=?",
                params![if copy {"Copy opened"} else {"Viewed"},at,digest])?;
    }
    if copy {
        db.exec("DELETE FROM conduct_links WHERE digest=?", [digest])?;
        return Ok(Ok(receipt(store, &dsp.id, id, time + WINDOW)));
    }
    db.exec("UPDATE conduct_links SET attempts=0,locked_until=0,viewed_at=COALESCE(viewed_at,?) WHERE digest=?",params![at,digest])?;
    let w = writeups::one(db, id)?;
    let subject = format!("{}.{}", digest, crypto::token()?);
    Ok(Ok(json!({
        "session":issue(store,&dsp.id,"respond",&subject,time+WINDOW),
        "notice":{"personName":w.row.person_name,"supervisorName":w.row.supervisor_name,
            "tier":w.row.tier,"suspension":w.row.suspension,"finalKind":w.row.final_kind,
            "writtenOn":w.row.written_on,"statement":w.statement,"prior":w.prior,"plan":w.plan}
    })))
}

pub(crate) fn original(store: &Store, dsp: &Dsp, body: &Value) -> Result<Reply> {
    v::fields(body, &["session"])?;
    let session = check(store, &dsp.id, "respond", v::text(body, "session", 1, 256)?)?;
    let (digest, _) = session.split_once('.').ok_or_else(closed)?;
    let db = store.dsp(&dsp.id)?;
    let invite = active(&db, digest)?;
    let w = writeups::one(&db, s(&invite, "writeup_id"))?;
    Ok(download(pdf::render(&w, None)?))
}

pub(crate) fn copy(store: &Store, dsp: &Dsp, body: &Value) -> Result<Reply> {
    v::fields(body, &["receipt"])?;
    let id = check(store, &dsp.id, "copy", v::text(body, "receipt", 1, 256)?)?;
    let (kind, data) = copies::read(store, &dsp.id, id)?;
    ensure(kind == "application/pdf", "conduct_link_closed", 410)?;
    Ok(download(data))
}

fn signature(body: &Value) -> Result<Vec<Vec<[u16; 2]>>> {
    let strokes: Vec<Vec<[u16; 2]>> = serde_json::from_value(body["strokes"].clone())
        .map_err(|_| Error::new("invalid_input", 400))?;
    let typed = v::text(body, "typed", 0, 80)?;
    let refuse = v::choice(body, "action", &["sign", "refuse"])? == "refuse";
    let ack = v::boolean(body, "acknowledged")?;
    let confirmed = v::boolean(body, "confirmed")?;
    ensure(
        if refuse {
            confirmed && !ack && typed.is_empty() && strokes.is_empty()
        } else {
            ack && !confirmed
                && !typed.chars().any(char::is_control)
                && if strokes.is_empty() {
                    !typed.trim().is_empty()
                } else {
                    typed.is_empty()
                        && strokes.iter().map(Vec::len).sum::<usize>() <= 2048
                        && strokes
                            .iter()
                            .any(|line| line.windows(2).any(|p| p[0] != p[1]))
                        && strokes.iter().all(|line| {
                            !line.is_empty() && line.iter().all(|[x, y]| *x <= 300 && *y <= 100)
                        })
                }
        },
        "invalid_input",
        400,
    )?;
    Ok(strokes)
}

pub(crate) fn respond(store: &Store, dsp: &Dsp, body: &Value) -> Result<Value> {
    v::fields(
        body,
        &[
            "session",
            "action",
            "comments",
            "acknowledged",
            "confirmed",
            "typed",
            "strokes",
        ],
    )?;
    let session = v::text(body, "session", 1, 256)?;
    let subject = check(store, &dsp.id, "respond", session)?;
    let (digest, _) = subject.split_once('.').ok_or_else(closed)?;
    let db = store.dsp(&dsp.id)?;
    db.transaction(|| complete(store, &db, dsp, digest, body))
}

fn complete(store: &Store, db: &Db, dsp: &Dsp, digest: &str, body: &Value) -> Result<Value> {
    let comments = v::text(body, "comments", 0, 240)?.trim();
    let strokes = signature(body)?;
    let refused = body["action"] == "refuse";
    // The same browser retrying the same response after a lost reply may
    // recover its receipt, without extending it or reopening the link.
    let proof = crypto::sha(serde_json::to_vec(body)?);
    if let Some((id, end)) = db.one_as::<(String, i64)>(
        "SELECT writeup_id,expires FROM conduct_responses WHERE receipt=? AND expires>?",
        params![proof, now()],
    )? {
        return Ok(receipt(store, &dsp.id, &id, end));
    }
    let link = active(db, digest)?;
    ensure(!flag(&link, "copy_only"), "conduct_link_closed", 410)?;
    let id = s(&link, "writeup_id");
    let w = writeups::unsigned(db, id, Some(n(&link, "revision")))?;
    let at = iso();
    let day = clock::today(&clock::zone(&dsp.timezone)?).to_string();
    let typed = s(body, "typed").trim();
    let response = pdf::Response {
        day: &day,
        at: &at,
        channel: s(&link, "channel"),
        comments,
        typed,
        strokes: &strokes,
        refused,
    };
    let bytes = pdf::render(&w, Some(&response))?;
    let end = now() + WINDOW;
    db.exec(
        "INSERT INTO conduct_responses(writeup_id,refused_on,receipt,expires) VALUES (?,?,?,?)",
        params![id, refused.then_some(&day), proof, end],
    )?;
    db.exec("INSERT INTO conduct_copies(writeup_id,media_type,bytes,added_by_name,added_at) VALUES (?,'application/pdf',?,?,?) \
            ON CONFLICT(writeup_id) DO UPDATE SET media_type=excluded.media_type,bytes=excluded.bytes,added_by_name=excluded.added_by_name,added_at=excluded.added_at",
            params![id,bytes,w.row.person_name,at])?;
    db.exec("UPDATE conduct_writeups SET signed_on=?,signed_at=?,updated_at=?,revision=revision+1 WHERE id=?",
            params![(!refused).then_some(day),(!refused).then_some(&at),at,id])?;
    db.exec(
        "INSERT INTO conduct_activity(writeup_id,revision,action,at,channel,destination,comments) \
            SELECT writeup_id,revision,?,?,channel,destination,? FROM conduct_links WHERE digest=?",
        params![
            if refused {
                "Refused to sign"
            } else {
                "Signed electronically"
            },
            at,
            comments,
            digest
        ],
    )?;
    db.exec("DELETE FROM conduct_links WHERE digest=?", [digest])?;
    Ok(receipt(store, &dsp.id, id, end))
}
