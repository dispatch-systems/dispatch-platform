//! Driver Match's endpoints: every person the DSP's features name, and the decisions that
//! join or part them, give them a role or take off a phone number someone added, which answer with nothing: the page reads itself
//! again. Its one permission gates them all.
use crate::{
    api::types::{GivenRole, MatchCounts},
    backend::{DriverMatchStore, details, gather::Known, overview},
};
use dispatch_core::{
    Error, Result,
    db::Store,
    foundation::validate as v,
    manifest::people::{self, Source},
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Member, Route, coalesced_read, read, write},
    },
};

const MANAGE: Dsp = Dsp("driver_match.manage");
pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/driver-match", MANAGE, page),
        read("/api/dsp/driver-match/left", MANAGE, left),
        // Every manager's sidebar asks for it on every page: they wait for one count, not one each.
        coalesced_read("/api/dsp/driver-match/counts", MANAGE, counts),
        read("/api/dsp/driver-match/people/{code}", MANAGE, person),
        write("/api/dsp/driver-match/merge", MANAGE, merge),
        write("/api/dsp/driver-match/split", MANAGE, split),
        write("/api/dsp/driver-match/apart", MANAGE, apart),
        write("/api/dsp/driver-match/confirm", MANAGE, confirm),
        write("/api/dsp/driver-match/role", MANAGE, give_role),
        write("/api/dsp/driver-match/phones/remove", MANAGE, remove_phone),
    ]
}
fn page(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&overview::shared(db, c.state, c.dsp_id())?.page())
}
fn left(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&overview::shared(db, c.state, c.dsp_id())?.left())
}
fn counts(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&MatchCounts {
        questions: overview::shared(db, c.state, c.dsp_id())?.questions.len(),
    })
}
fn person(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let dsp = c.dsp_id();
    let known = || Known::shared(db, c.state, dsp);
    Reply::of(&details::details(db, dsp, input.param("code"), known)?)
}
/// The source and ID a decision names, of the sources this build has.
fn source_id(b: &serde_json::Value) -> Result<(Source, &str)> {
    let source = Source::parse(v::text(b, "source", 1, 32)?)
        .ok_or_else(|| Error::new("invalid_input", 400))?;
    Ok((source, v::text(b, "id", 1, 64)?))
}
/// `code`'s IDs move to `into`.
fn merge(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "into"])?;
    db.merge_people(c, v::text(b, "code", 6, 6)?, v::text(b, "into", 6, 6)?)?;
    Ok(Reply::ok())
}
/// One of `code`'s IDs moves to a new person.
fn split(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "source", "id"])?;
    let (source, id) = source_id(b)?;
    db.split_off(c, v::text(b, "code", 6, 6)?, source, id)?;
    Ok(Reply::ok())
}
/// One of `code`'s IDs a match joined is confirmed as theirs.
fn confirm(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "source", "id"])?;
    let (source, id) = source_id(b)?;
    db.confirm_link(c, v::text(b, "code", 6, 6)?, source, id)?;
    Ok(Reply::ok())
}
/// `code` is given `role`, or with `null` has theirs from their sources again.
fn give_role(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "role"])?;
    let role = b
        .get("role")
        .ok_or_else(|| Error::new("invalid_input", 400))?;
    let given = match role {
        serde_json::Value::Null => None,
        _ => Some(
            GivenRole::parse(v::text(b, "role", 1, 32)?)
                .ok_or_else(|| Error::new("invalid_input", 400))?,
        ),
    };
    db.give_role(c, v::text(b, "code", 6, 6)?, given)?;
    Ok(Reply::ok())
}
/// The phone number `phone` someone added to `code` is taken off them.
fn remove_phone(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "phone"])?;
    people::remove_phone(
        db,
        c,
        v::text(b, "code", 6, 6)?,
        v::text(b, "phone", 1, 32)?,
    )?;
    Ok(Reply::ok())
}
fn apart(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["code", "other"])?;
    db.keep_apart(c, v::text(b, "code", 6, 6)?, v::text(b, "other", 6, 6)?)?;
    Ok(Reply::ok())
}
