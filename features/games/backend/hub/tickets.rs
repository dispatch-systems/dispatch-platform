//! The tickets that sign a browser in at the hub: whoever has one is who it says, once and for a
//! minute.
use super::{Hub, PAGE_WAITS, Person, administers, still, storage::HubStore, sync};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use dispatch_core::{
    Changes, Error, Result, State,
    accounts::Context,
    db::{Store, now},
    foundation::crypto,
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
    Member(Member),
    Admin,
}
#[derive(Serialize)]
pub(super) struct Member {
    dsp: String,
    member: String,
    #[serde(flatten)]
    person: Person,
}
impl Member {
    /// Whoever acts in `c`, and whether the hub knows them.
    fn of(db: &Store, c: Context) -> Result<(Self, bool)> {
        let known = db.hub_knows(&c.dsp.id, &c.acting.id)?;
        let person = db
            .members(&c.dsp.id)?
            .into_iter()
            .find(|row| row.user_id == c.acting.id)
            .ok_or_else(|| Error::new("permission_denied", 403))?;
        let member = Self {
            dsp: c.dsp.id,
            member: c.acting.id,
            person: person.into(),
        };
        Ok((member, known))
    }
}

/// A ticket for whoever `asking` lets in, in their DSP: the hub's administrator, or the member
/// they are there, whom the hub is told of first if it doesn't know them.
pub(crate) async fn member(
    state: &Arc<State>,
    hub: &Hub,
    asking: impl Fn(&Store) -> Result<Context> + Clone + Send + 'static,
) -> Result<String> {
    let asks = asking.clone();
    let found = state
        .read(move |db| {
            let c = asks(db)?;
            if administers(&c) {
                return Ok(None);
            }
            Ok(Some(Member::of(db, c)?))
        })
        .await?;
    let Some((member, known)) = found else {
        return admin(hub);
    };
    if known {
        return hub.ticket(Who::Member(member));
    }
    let dsp = member.dsp.clone();
    let asks = still(asking, (member.dsp, member.member));
    let turn = sync::turn(&dsp, PAGE_WAITS).await?;
    let arrives = asks.clone();
    state
        .write(Changes::Nothing, move |db| {
            let c = arrives(db)?;
            db.hub_arrives(&c.dsp.id, &c.acting.id)
        })
        .await?;
    // Kept until they're read again: whoever arrives next has the hub told of the DSP anew.
    let _turn = sync::tell(state, hub, &dsp, turn, PAGE_WAITS).await?;
    let (member, known) = state.read(move |db| Member::of(db, asks(db)?)).await?;
    if !known {
        // They left and came back meanwhile: asking again has the hub told of them again.
        return Err(Error::busy("games_hub_member_missed"));
    }
    hub.ticket(Who::Member(member))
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
