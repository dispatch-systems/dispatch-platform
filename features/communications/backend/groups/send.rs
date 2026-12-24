//! Messaging a group. Someone at the DSP picks whom, and writes: the group is kept with its
//! message, due to go to each of its people, their own copy in their own direct message with the
//! app, under the sender's full name and photo, as an answer goes. `slack::delivery` sends each
//! in the background, reading what it says and keeping what came of it here.
use super::{
    one,
    storage::{
        deliveries::{Delivered, DeliveryStore},
        groups::{GroupStore, Member, Writing},
    },
};
use crate::{
    api::types::{Group, GroupEntry},
    backend::{
        compose, initials, live,
        slack::{
            delivery::{Due, Outcome, Post},
            files::FileStore,
            sender,
        },
        storage::DOMAIN,
    },
    integrations::messages::ID,
};
use dispatch_core::{
    Changes, Error, Result, State, accounts::Context, db::Store, ensure, server::http::route::Dsp,
};
use dispatch_slack::kit;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// The most people a group may have: as many as are listed to message.
pub const PEOPLE_MOST: usize = 2000;
/// The longest a group's name may be, in characters.
pub const NAME_MOST: usize = 100;

/// Makes a group of `people`, each a workspace and a member's ID there, named `name`, by the
/// member `c`, with what they wrote and the photos they added, due to go to each: the group, as
/// the list reads it. Each person gets it once: two accounts of one person are one.
#[allow(clippy::too_many_arguments)]
pub async fn create(
    state: &Arc<State>,
    c: &Context,
    access: Dsp,
    name: &str,
    people: &[(String, String)],
    written: &str,
    photos: &[String],
) -> Result<Group> {
    let written = compose::checked(written, photos, false, compose::SLACK)?.to_owned();
    let name = name.trim().to_owned();
    ensure(
        !name.is_empty()
            && name.chars().count() <= NAME_MOST
            && !people.is_empty()
            && people.len() <= PEOPLE_MOST,
        "invalid_input",
        400,
    )?;
    let dsp = c.dsp.id.clone();
    let (shared, c, asked, photos) = (state.clone(), c.clone(), people.to_vec(), photos.to_vec());
    let group = state
        .write(Changes::Domain(dsp.clone(), DOMAIN), move |db| {
            let c = access.revalidate(db, &c)?;
            let dsp = c.dsp.id.as_str();
            let members = reachable(db, &shared, dsp, &asked)?;
            let user = &c.acting;
            let letters = initials::of(&user.first_name, &user.last_name);
            let writing = Writing {
                text: &written,
                by: &user.id,
                name: &sender::name(user),
                initials: letters.as_deref(),
                photos: &photos,
            };
            let kept = db.create_communications_group(dsp, &name, &members, &writing)?;
            one(db, &shared, dsp, &kept.id)
        })
        .await?;
    live::changed(state, &dsp);
    Ok(group)
}

/// `asked`, each a workspace and a member's ID there, as a group's people: each an active member
/// of a workspace where Communications works, under the name Slack gives them, each person once.
fn reachable(
    db: &Store,
    state: &State,
    dsp: &str,
    asked: &[(String, String)],
) -> Result<Vec<Member>> {
    let on = kit::workspaces_on(db, dsp, ID)?;
    let members: HashMap<(String, String), String> = kit::members(db, dsp)?
        .into_iter()
        .filter(|(team, member)| member.active && on.contains(team))
        .map(|(team, member)| ((team, member.user), member.name))
        .collect();
    let everyone = dispatch_core::manifest::people::everyone(db, state, dsp)?;
    let mut seen = HashSet::new();
    let mut listed = Vec::new();
    for (team, user) in asked {
        let name = members
            .get(&(team.clone(), user.clone()))
            .ok_or_else(|| Error::new("communications_contact_not_found", 404))?;
        let id = kit::member_id(team, user);
        let person = everyone
            .holding(kit::SOURCE, &id)
            .map(|person| person.code.clone());
        if seen.insert(person.unwrap_or(id)) {
            listed.push(Member {
                team: team.clone(),
                user: user.clone(),
                name: name.clone(),
            });
        }
    }
    Ok(listed)
}

/// Writes the group `id` what the member `c` wrote, with the photos they added, due to go to the
/// same people: the message, as the group's page reads it.
pub async fn again(
    state: &Arc<State>,
    c: &Context,
    access: Dsp,
    id: &str,
    written: &str,
    photos: &[String],
) -> Result<GroupEntry> {
    let written = compose::checked(written, photos, false, compose::SLACK)?.to_owned();
    let dsp = c.dsp.id.clone();
    let (shared, c, group, photos) = (state.clone(), c.clone(), id.to_owned(), photos.to_vec());
    let entry = state
        .write(Changes::Domain(dsp.clone(), DOMAIN), move |db| {
            let c = access.revalidate(db, &c)?;
            let dsp = c.dsp.id.as_str();
            let user = &c.acting;
            let letters = initials::of(&user.first_name, &user.last_name);
            let writing = Writing {
                text: &written,
                by: &user.id,
                name: &sender::name(user),
                initials: letters.as_deref(),
                photos: &photos,
            };
            let message = db.add_communications_group_message(dsp, &group, &writing)?;
            let opened = super::opened(db, &shared, dsp, &group, None)?;
            opened
                .entries
                .into_iter()
                .find(|entry| entry.id == message)
                .ok_or_else(|| Error::new("communications_group_not_found", 404))
        })
        .await?;
    live::changed(state, &dsp);
    Ok(entry)
}

/// What the copy `item` of a group's message posts.
pub(crate) fn prepare(db: &Store, dsp: &str, item: &Due) -> Result<Post> {
    let message = db
        .communications_group_message(dsp, &item.message)?
        .ok_or_else(|| Error::new("communications_group_not_found", 404))?;
    let email = db
        .members(dsp)?
        .into_iter()
        .find(|each| each.user_id == message.sent_by)
        .map(|each| each.email);
    Ok(Post {
        text: message.text,
        name: message.sender_name,
        email,
        initials: message.sender_initials,
        photos: db.communications_group_files(dsp, std::slice::from_ref(&item.message))?,
        uploaded: db.communications_group_uploads(dsp, &item.message, &item.team)?,
    })
}

/// Keeps what trying to send the copy `item` of a group's message came to.
pub(crate) fn finish(db: &Store, dsp: &str, item: &Due, outcome: &Outcome) -> Result<()> {
    match outcome {
        Outcome::Sent {
            name,
            channel,
            ts,
            at,
            photos,
        } => {
            let delivered = Delivered {
                channel,
                ts,
                at: *at,
                photos,
            };
            db.deliver_communications_message(dsp, item, name, &delivered)
        }
        Outcome::Later {
            reason,
            at,
            counted,
            unposted,
        } => db.retry_communications_delivery(dsp, item, *at, reason, *counted, *unposted),
        Outcome::Failed { reason } => db.fail_communications_delivery(dsp, item, reason),
    }
}
