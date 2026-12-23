//! The tickets that sign a browser in at the hub: whoever has one is who it says, once and for a
//! minute.
use super::{Hub, PAGE_WAITS, Person, administers, storage::HubStore, sync};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use dispatch_core::{
    Error, Result, State,
    db::now,
    foundation::crypto,
    server::http::{
        input::Input,
        route::{Dsp, Grant},
    },
};
use serde::Serialize;
use std::sync::Arc;

#[derive(Serialize)]
struct Ticket {
    id: String,
    at: i64,
    #[serde(flatten)]
    who: Who,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum Who {
    Member {
        dsp: String,
        member: String,
        #[serde(flatten)]
        person: Person,
    },
    Admin,
}

/// A ticket for whoever `input` is from, in their DSP: the hub's administrator, or the member they
/// are there, whom the hub is told of first if it doesn't know them.
pub(crate) async fn member(
    state: &Arc<State>,
    hub: &Hub,
    input: Input,
    access: Dsp,
) -> Result<String> {
    let found = state
        .read(move |db| {
            let c = access.authorize(db, &input)?;
            if administers(&c) {
                return Ok(None);
            }
            let (dsp, member) = (c.dsp.id, c.acting.id);
            let person = db
                .members(&dsp)?
                .into_iter()
                .find(|row| row.user_id == member)
                .ok_or_else(|| Error::new("permission_denied", 403))?;
            let known = db.hub_knows(&dsp, &member)?;
            Ok(Some((dsp, member, person.into(), known)))
        })
        .await?;
    let Some((dsp, member, person, known)) = found else {
        return admin(hub);
    };
    if !known {
        let (at, user) = (dsp.clone(), member.clone());
        state
            .run_bookkeeping(move |db| db.hub_arrives(&at, &user))
            .await?;
        sync::tell(state, hub, &dsp, PAGE_WAITS).await?;
    }
    hub.ticket(Who::Member {
        dsp,
        member,
        person,
    })
}
/// A ticket for the hub's administrator.
pub(crate) fn admin(hub: &Hub) -> Result<String> {
    hub.ticket(Who::Admin)
}
impl Hub {
    fn ticket(&self, who: Who) -> Result<String> {
        self.signed(&Ticket {
            id: crypto::hex(&crypto::random::<16>()?),
            at: now(),
            who,
        })
    }
    fn signed(&self, ticket: &Ticket) -> Result<String> {
        let payload = B64.encode(serde_json::to_vec(ticket)?);
        let signature = crypto::sign(self.secret.as_bytes(), &format!("ticket.{payload}"));
        Ok(format!("{payload}.{signature}"))
    }
}

#[cfg(test)]
#[path = "../../tests/backend/hub_tickets.rs"]
mod tests;
