//! The read side: a window's exact origins, from sparse boundary seeks and source rows read by
//! their exact place, and the rows beside any window's selection, each as the one projection of
//! a source row names who sent it.
use super::{
    super::{model::Reference, people::People, texts::numbers::Numbers, windows::OriginSelection},
    algorithm, invariant,
    source::{Place, Topology, Transport, adjacent, by_id, neighbor},
    state,
};
use crate::api::types::{
    DayOrigin, MessageGroup, MessageNeighbor, MessageSenderIdentity, RunOrigin, SelectionOrigins,
    Sender, WindowOrigins,
};
use dispatch_core::{
    Result,
    db::{Db, FromRow, Row},
    ensure,
    foundation::observability,
};
use jiff::tz::TimeZone;
use rusqlite::params;
use serde_json::json;

/// A source row's render identity, for an origin or a selection's neighbor, obtained by exact
/// source PK/place or one neighbor seek only. The group JOIN and People/Numbers calls are the
/// same projection owners as body hydration.
struct Projection {
    topology: Topology,
    name: Option<String>,
    group_name: Option<String>,
}
impl FromRow for Projection {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            topology: Topology::from_row(row)?,
            name: row.get("sender_name")?,
            group_name: row.get("group_name")?,
        })
    }
}
impl Projection {
    /// What a projection reads of a source row: its topology, the name it keeps for its sender
    /// and its group's name.
    fn columns(transport: Transport) -> String {
        let group_name = if transport == Transport::Slack {
            "g.name"
        } else {
            "NULL"
        };
        format!(
            "{},m.sender_name,{group_name} AS group_name",
            transport.columns()
        )
    }
    /// Who sent the row, exactly as conversations::messages / texts::reading::messages name a
    /// message's sender, without hydrating a Message: the member or the automation, under the
    /// name the row keeps, else the phone, under its current name. `Transport::columns` decides
    /// which a row has: Slack's sender is sent_by when present; a text has a member, an
    /// automation or a phone only when outgoing.
    fn sender(&self, numbers: Option<&Numbers>) -> Option<MessageSenderIdentity> {
        let row = &self.topology;
        let kept = row.sent_by.is_some() || row.automation.is_some();
        kept.then(|| MessageSenderIdentity {
            user_id: row.sent_by.clone(),
            phone_id: None,
            automation_id: row.automation.clone().filter(|_| row.sent_by.is_none()),
            name: self.name.clone().unwrap_or_default(),
        })
        .or_else(|| {
            row.phone_id.as_ref().map(|id| MessageSenderIdentity {
                user_id: None,
                phone_id: Some(id.clone()),
                automation_id: None,
                name: numbers
                    .and_then(|numbers| numbers.phone(id))
                    .unwrap_or("Phone")
                    .to_owned(),
            })
        })
    }
    /// The row as a selection's neighbor: its place and writer, nothing of its body.
    fn beside(self, numbers: Option<&Numbers>) -> MessageNeighbor {
        let sender = self.sender(numbers);
        let row = self.topology;
        MessageNeighbor {
            id: row.id,
            ts: row.ts,
            at: row.at,
            direction: row.direction,
            sender,
            group_id: row.group_id,
            number: row.number,
        }
    }
    fn shown(self, people: &People, numbers: Option<&Numbers>) -> RunOrigin {
        let sender = self.sender(numbers).map(|sender| match &sender.user_id {
            Some(user) => people.sent_by(user, &sender.name),
            None => Sender {
                user_id: None,
                phone_id: sender.phone_id,
                automation_id: sender.automation_id,
                name: sender.name,
                code: None,
                photo: None,
            },
        });
        let row = self.topology;
        RunOrigin {
            id: row.id,
            ts: row.ts,
            at: row.at,
            direction: row.direction,
            sender,
            group: row
                .group_id
                .zip(self.group_name)
                .map(|(id, name)| MessageGroup { id, name }),
            number: row.number,
        }
    }
}
pub(crate) fn identity(sender: &Sender) -> MessageSenderIdentity {
    MessageSenderIdentity {
        user_id: sender.user_id.clone(),
        phone_id: sender.phone_id.clone(),
        automation_id: sender.automation_id.clone(),
        name: sender.name.clone(),
    }
}
fn compact(row: &RunOrigin) -> MessageNeighbor {
    MessageNeighbor {
        id: row.id.clone(),
        ts: row.ts.clone(),
        at: row.at,
        direction: row.direction,
        sender: row.sender.as_ref().map(identity),
        group_id: row.group.as_ref().map(|group| group.id.clone()),
        number: row.number.clone(),
    }
}
fn project(
    db: &Db,
    transport: Transport,
    conversation: &str,
    key: &Topology,
    people: &People,
    numbers: Option<&Numbers>,
) -> Result<RunOrigin> {
    let row: Projection = db
        .one_as(
            &format!(
                "SELECT {} FROM {} m {} WHERE m.id=? AND m.conversation_id=?",
                Projection::columns(transport),
                transport.source(),
                transport.join()
            ),
            params![key.id, conversation],
        )?
        .ok_or_else(invariant)?;
    ensure(
        row.topology.ts == key.ts && row.topology.at == key.at,
        "communications_origins_invariant",
        500,
    )?;
    Ok(row.shown(people, numbers))
}
/// The source row just before or after `place` in `reference`'s conversation, of what the DSP
/// sent alone when `outgoing`, as a window's render context names a selection's neighbor. One
/// indexed seek of the source table: it reads no origin state, so it needs no ready generation
/// and answers no origin invariant.
pub(crate) fn beside(
    db: &Db,
    reference: &Reference,
    place: Place<'_>,
    after: bool,
    outgoing: bool,
    numbers: Option<&Numbers>,
) -> Result<Option<MessageNeighbor>> {
    let transport = Transport::of(reference);
    let row: Option<Projection> = adjacent(
        db,
        transport,
        reference.id(),
        &place,
        after,
        outgoing,
        &Projection::columns(transport),
    )?;
    Ok(row.map(|row| row.beside(numbers)))
}
/// Sparse boundary seeks. Joins happen AFTER the one-row seek, so no SQL filter can turn a
/// missing source/group into a backward history walk.
enum BoundarySeek<'a> {
    Run,
    Day,
    Sender { day: &'a Topology },
}
struct Boundary {
    id: String,
    ts: String,
    at: i64,
    run_starts_day: bool,
}
impl FromRow for Boundary {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            ts: row.get("ts")?,
            at: row.get("at")?,
            run_starts_day: row.get("run_starts_day")?,
        })
    }
}
fn seek(
    db: &Db,
    transport: Transport,
    conversation: &str,
    generation: &str,
    key: &Topology,
    query: BoundarySeek<'_>,
) -> Result<Option<(Topology, bool)>> {
    // Sparse flags must seek their partial index. SQLite may prefer the wider primary
    // key for Slack's message_id projection and then filter an entire history prefix.
    // Only a run needs the day flag. Keep the text sender seek covered by its index.
    let (subset, index, lower, run_starts_day) = match query {
        BoundarySeek::Run => ("", String::new(), None, "m.day_start=1"),
        BoundarySeek::Day => (
            " AND m.day_start=1",
            format!(" INDEXED BY {}_days", transport.boundaries()),
            None,
            "0",
        ),
        BoundarySeek::Sender { day } => (
            " AND m.sender_present=1",
            format!(" INDEXED BY {}_senders", transport.boundaries()),
            Some(day),
            "0",
        ),
    };
    let bound = transport.bound("m", if lower.is_some() { "<" } else { "<=" }, 3, 4, 5);
    let lower_sql = if lower.is_some() {
        format!(" AND {}", transport.bound("m", ">=", 6, 7, 8))
    } else {
        String::new()
    };
    let columns = match transport {
        Transport::Slack => "m.message_id AS id,m.ts,0 AS at",
        Transport::Text => "m.id,printf('%013d',m.at)||':'||m.id AS ts,m.at",
    };
    let sql = format!(
        "SELECT {columns},{run_starts_day} AS run_starts_day FROM {} m{index} WHERE m.conversation_id=?1 \
        AND m.generation=?2 AND {bound}{subset}{lower_sql} AND ?3 IS NOT NULL AND ?5 IS NOT NULL {} \
        ORDER BY {} LIMIT 1",
        transport.boundaries(),
        if lower.is_some() {
            "AND ?6 IS NOT NULL AND ?8 IS NOT NULL"
        } else {
            ""
        },
        transport.order(true)
    );
    let found: Option<Boundary> = if let Some(lower) = lower {
        db.one_as(
            &sql,
            params![
                conversation,
                generation,
                key.ts,
                key.at,
                key.id,
                lower.ts,
                lower.at,
                lower.id
            ],
        )?
    } else {
        db.one_as(
            &sql,
            params![conversation, generation, key.ts, key.at, key.id],
        )?
    };
    // Slack boundary stores exact ts/id, not at. Resolve the real persisted milliseconds by PK.
    found
        .map(|key| {
            by_id(db, transport, &key.id)?
                .filter(|row| {
                    row.conversation_id.as_deref() == Some(conversation)
                        && row.ts == key.ts
                        && (transport == Transport::Slack || row.at == key.at)
                })
                .map(|row| (row, key.run_starts_day))
                .ok_or_else(invariant)
        })
        .transpose()
}
fn selection(
    db: &Db,
    transport: Transport,
    conversation: &str,
    generation: &str,
    selected: OriginSelection<'_>,
    people: &People,
    numbers: Option<&Numbers>,
) -> Result<Option<SelectionOrigins>> {
    let Some(first) = selected.messages.first() else {
        return Ok(None);
    };
    let key = Topology {
        id: first.id.clone(),
        conversation_id: Some(conversation.to_owned()),
        ts: first.ts.clone(),
        at: first.at,
        direction: first.direction,
        sent_by: None,
        phone_id: None,
        automation: None,
        group_id: None,
        number: None,
    };
    let (run, starts_day) = seek(
        db,
        transport,
        conversation,
        generation,
        &key,
        BoundarySeek::Run,
    )?
    .ok_or_else(invariant)?;
    // Every day starts a run. If the latest run starts the day, its verified row
    // is also the latest day boundary and [day, run) contains no earlier sender.
    let (day, sender) = if starts_day {
        (None, None)
    } else {
        let (day, _) = seek(
            db,
            transport,
            conversation,
            generation,
            &key,
            BoundarySeek::Day,
        )?
        .ok_or_else(invariant)?;
        let sender = seek(
            db,
            transport,
            conversation,
            generation,
            &run,
            BoundarySeek::Sender { day: &day },
        )?;
        (Some(day), sender)
    };
    let at_run_start =
        run.id == key.id && run.ts == key.ts && run.at == key.at && run.direction == key.direction;
    let hydrated_start = at_run_start && !db.0.is_autocommit();
    // Context keeps a group ID even if the joined name is missing. The origin
    // drops such a group, so only an ungrouped predecessor is interchangeable.
    let previous = selected
        .previous
        .filter(|row| hydrated_start && row.group_id.is_none());
    // The sparse sender can start a long run. Only its exact verified row
    // can supply the stored name, even when the predecessor has the same writer.
    let sent_before_origin = match (sender, previous) {
        (Some((key, _)), Some(row))
            if row.id == key.id
                && row.ts == key.ts
                && row.at == key.at
                && row.direction == key.direction =>
        {
            row.sender.clone()
        }
        (Some((key, _)), _) => project(db, transport, conversation, &key, people, numbers)?
            .sender
            .as_ref()
            .map(identity),
        (None, _) => None,
    };
    // Only the verified first message of the conversation rules out a predecessor.
    let before_origin = if starts_day && at_run_start && selected.starts_conversation {
        None
    } else if let Some(row) = previous {
        Some(row.clone())
    } else if starts_day {
        neighbor(db, transport, conversation, &run, false)?
            .map(|key| project(db, transport, conversation, &key, people, numbers))
            .transpose()?
            .as_ref()
            .map(compact)
    } else {
        adjacent::<Projection>(
            db,
            transport,
            conversation,
            &Place {
                ts: &run.ts,
                at: run.at,
                id: &run.id,
            },
            false,
            false,
            &Projection::columns(transport),
        )?
        .map(|row| compact(&row.shown(people, numbers)))
    };
    // A text hydrated at the verified run start already has its sender, even
    // when absent. Outside the snapshot a name alone could have changed.
    let origin = if transport == Transport::Text && hydrated_start {
        RunOrigin {
            id: key.id,
            ts: key.ts,
            at: run.at,
            direction: run.direction,
            sender: first.sender.clone(),
            group: None,
            number: run.number.clone(),
        }
    } else {
        project(db, transport, conversation, &run, people, numbers)?
    };
    let day = day.unwrap_or(run);
    Ok(Some(SelectionOrigins {
        origin,
        before_origin,
        sent_before_origin,
        first_day: DayOrigin {
            id: day.id,
            ts: day.ts,
            at: day.at,
            number: day.number,
        },
    }))
}
/// In a transaction both slices must be hydrated in that same DSP snapshot with
/// these People and Numbers. Unready is explicit; HTTP never backfills, repairs,
/// scans a prefix or hydrates an origin body.
pub(crate) fn read(
    db: &Db,
    reference: &Reference,
    zone: &TimeZone,
    selected: OriginSelection<'_>,
    latest: OriginSelection<'_>,
    people: &People,
    numbers: Option<&Numbers>,
) -> Result<WindowOrigins> {
    let transport = Transport::of(reference);
    let mut answer = WindowOrigins {
        version: 1,
        algorithm: algorithm(),
        time_zone: zone.iana_name().unwrap_or_default().to_owned(),
        ready: false,
        selected: None,
        latest: None,
    };
    let Some(index) = state(db, transport, reference.id())?
        .filter(|index| index.ready(zone.iana_name().unwrap_or_default()))
    else {
        return Ok(answer);
    };
    let generation = index.generation.as_deref().ok_or_else(invariant)?;
    let lookup = |messages| {
        selection(
            db,
            transport,
            reference.id(),
            generation,
            messages,
            people,
            numbers,
        )
    };
    // In this snapshot only the first message determines a selection's origins.
    let same_start = selected
        .messages
        .first()
        .zip(latest.messages.first())
        .is_some_and(|(a, b)| {
            a.id == b.id && a.ts == b.ts && a.at == b.at && a.direction == b.direction
        });
    let facts = || -> Result<_> {
        let selected = lookup(selected)?;
        let latest = if same_start {
            selected.clone()
        } else {
            lookup(latest)?
        };
        Ok((selected, latest))
    };
    match facts() {
        Ok((selected, latest)) => {
            answer.ready = true;
            answer.selected = selected;
            answer.latest = latest;
        }
        Err(error) if error.code == "communications_origins_invariant" => {
            observability::event(
                "error",
                "communications_origins_invariant",
                json!({"conversationId":reference.id()}),
            );
        }
        Err(error) => return Err(error),
    }
    Ok(answer)
}
