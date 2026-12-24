//! Who on the team edits the DSP's Documents in Google. Everyone who holds Use Documents gets
//! the main folder shared with them, and through it everything inside: at the Google account
//! they linked, or else their Dispatch email. Google refuses an address that is no Google
//! account, so Dispatch emails that member, once, how to link one, and Documents asks them to
//! until they do. Members who leave, or no longer use Documents, lose the share Dispatch gave
//! them. A file someone else owns, which Documents holds a shortcut to, is shared with them
//! too, as far as the account may share it.
use super::{
    access::{self, on_drive},
    drive::{Refused, Share},
    google::{self, Google},
    grant::{self, Grant},
    storage::{DocumentsStore, Person, SharedFile, Sharing},
};
use crate::api::types::{GoogleSignIn, MySharing, SharingState};
use dispatch_core::{
    Changes, Result, State,
    accounts::Context,
    db::{Store, iso},
    ensure,
    foundation::{config::Site, crypto, observability},
    server::{http::route::Dsp, mail::templates},
};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc};

/// The kind of email Dispatch sends a member who needs a Google account.
pub const GOOGLE_ACCOUNT_MAIL: &str = "documents.google_account";

/// A member who should edit in Google: they hold Use Documents.
struct Member {
    user: String,
    email: String,
}
fn members(db: &Store, dsp: &str) -> Result<Vec<Member>> {
    let mut wanted = Vec::new();
    for member in db.members(dsp)? {
        let holds = member.owner
            || db.grant(&member.user_id, dsp)?.is_some_and(|grant| {
                grant.owner || grant.permissions.iter().any(|p| p == "documents.use")
            });
        if holds {
            wanted.push(Member {
                user: member.user_id,
                email: member.email.to_lowercase(),
            });
        }
    }
    Ok(wanted)
}

/// Whether the team changed since the folder was last shared: someone joined or left, gained
/// or lost Use Documents, is shared at an address they moved on from, or isn't shared yet at
/// the one they moved to. Asks nothing of Google, so it can be checked every minute.
pub fn stale(db: &Store, dsp: &str) -> Result<bool> {
    Ok(changed(&members(db, dsp)?, &db.documents_people(dsp)?))
}
fn changed(wanted: &[Member], people: &[Person]) -> bool {
    wanted.len() != people.len()
        || wanted.iter().any(|member| {
            people
                .iter()
                .find(|person| person.user == member.user)
                .is_none_or(|person| match &person.shared {
                    Some((email, _)) => {
                        let target = person.linked.as_deref().unwrap_or(&member.email);
                        !email.eq_ignore_ascii_case(target)
                    }
                    None => moving(person),
                })
        })
}
/// Whether the member's share at an address they moved on from was taken back, and the
/// folder not yet shared at the new one: the DSP was disabled between the two.
fn moving(person: &Person) -> bool {
    person.sharing == Sharing::Shared && person.shared.is_none()
}

/// Captures the current grant once; queued callbacks use sync_for with their existing owner.
pub async fn sync(state: &Arc<State>, dsp: &str) -> Result<Vec<Share>> {
    let owner = grant::capture(state, dsp, None).await?;
    sync_for(state, &owner).await
}
pub(super) async fn sync_for(state: &Arc<State>, owner: &Grant) -> Result<Vec<Share>> {
    let _held = owner.mirror.sharing.lock().await;
    sync_held(state, owner).await
}
async fn sync_held(state: &Arc<State>, owner: &Grant) -> Result<Vec<Share>> {
    let (drive, mut shares) = on_drive!(
        state,
        owner,
        drive,
        drive
            .google
            .shares(&drive.access, &owner.connection.folder_id)
    )?;
    let (wanted, people, name) = owner
        .read(state, |db, owner| {
            let dsp = &owner.key.dsp;
            Ok((
                members(db, dsp)?,
                db.documents_people(dsp)?,
                db.find_dsp(dsp)?.name,
            ))
        })
        .await?;
    let mut done = Done::default();
    let shared = share_folder(&drive, &wanted, people, &mut shares, &mut done).await;
    // What Google did is kept, even when Google was asked nothing more, as with the DSP
    // disabled meanwhile: the next sync goes on from there.
    save(state, owner, done, name).await?;
    share_files(state, &drive, &shared?).await?;
    access::current(state, owner).await?;
    Ok(shares)
}

/// What sharing the folder has done so far, to be saved.
#[derive(Default)]
struct Done {
    changed: Vec<Person>,
    /// Those who left, once the folder is taken back from them.
    gone: Vec<Person>,
    /// The members to email how to link a Google account.
    mail: Vec<String>,
}

/// Shares the folder with each member in `wanted` and takes it back from the rest of `people`,
/// up to the first call that fails. Answers the addresses it's shared with the members at, for
/// the files shared with them too.
async fn share_folder(
    drive: &access::Drive,
    wanted: &[Member],
    people: Vec<Person>,
    shares: &mut Vec<Share>,
    done: &mut Done,
) -> Result<Vec<String>> {
    let mut addresses = Vec::new();
    for member in wanted {
        let before = people.iter().find(|person| person.user == member.user);
        let mut person = before.cloned().unwrap_or(Person {
            user: member.user.clone(),
            linked: None,
            shared: None,
            sharing: Sharing::NeedsAccount,
            emailed_at: None,
        });
        let shared = share_with(drive, member, &mut person, shares).await;
        if let (Sharing::Shared, Some((email, _))) = (&person.sharing, &person.shared) {
            addresses.push(email.clone());
        }
        // Someone new whose share failed isn't saved, so the minute's check still finds them
        // missing and shares with them.
        if before != Some(&person) && (before.is_some() || shared.is_ok()) {
            done.changed.push(person);
        }
        if shared? {
            done.mail.push(member.user.clone());
        }
    }
    let left = people
        .into_iter()
        .filter(|person| !wanted.iter().any(|member| member.user == person.user));
    for person in left {
        if let Some((_, id)) = &person.shared {
            take_back(drive, id, shares).await?;
        }
        done.gone.push(person);
    }
    Ok(addresses)
}

/// Shares the folder with `member` at the account they linked, or else their Dispatch email,
/// and notes in `person` what Google did, also when a later call fails. Answers whether to
/// email them how to link a Google account.
async fn share_with(
    drive: &access::Drive,
    member: &Member,
    person: &mut Person,
    shares: &mut Vec<Share>,
) -> Result<bool> {
    let target = person
        .linked
        .clone()
        .unwrap_or_else(|| member.email.clone());
    let has = shares.iter().find(|share| {
        share.kind == "user"
            && share
                .email_address
                .as_deref()
                .is_some_and(|other| other.eq_ignore_ascii_case(&target))
    });
    if let Some(share) = has {
        person.shared = Some((target, share.id.clone()));
        person.sharing = Sharing::Shared;
        return Ok(false);
    }
    // A share at an address they moved on from goes.
    if let Some((_, old)) = &person.shared {
        take_back(drive, old, shares).await?;
        person.shared = None;
    }
    let folder = &drive.owner.connection.folder_id;
    match drive.google.share(&drive.access, folder, &target).await? {
        Ok(id) => {
            shares.push(Share {
                id: id.clone(),
                role: "writer".into(),
                kind: "user".into(),
                email_address: Some(target.clone()),
            });
            person.shared = Some((target, id));
            person.sharing = Sharing::Shared;
        }
        Err(Refused::NoGoogleAccount) => {
            person.sharing = Sharing::NeedsAccount;
            if person.emailed_at.is_none() {
                person.emailed_at = Some(iso());
                return Ok(true);
            }
        }
        Err(Refused::Other(code)) => person.sharing = Sharing::Refused(code),
    }
    Ok(false)
}

/// Takes back the folder's share `id`.
async fn take_back(drive: &access::Drive, id: &str, shares: &mut Vec<Share>) -> Result<()> {
    let folder = &drive.owner.connection.folder_id;
    drive.google.unshare(&drive.access, folder, id).await?;
    shares.retain(|share| share.id != id);
    Ok(())
}

/// Saves what sharing the folder did, and emails the members who need a Google account.
async fn save(state: &Arc<State>, owner: &Grant, done: Done, name: String) -> Result<()> {
    let origin = state.config.origin.clone();
    let dev = state.config.environment.is_preview();
    owner
        .run_finished(state, move |db, owner| {
            let dsp = &owner.key.dsp;
            for person in &done.changed {
                db.save_documents_person(dsp, person)?;
            }
            for person in &done.gone {
                db.remove_documents_person(dsp, &person.user)?;
            }
            for user in &done.mail {
                email(db, dsp, user, &name, &origin, dev);
            }
            Ok(())
        })
        .await
}

/// Shares each file someone else owns that Documents holds a shortcut to with everyone the
/// folder is shared with, as far as the account may share it, and takes back the shares
/// Dispatch made from those who left, and of files no longer in Documents. Shares anyone else
/// made stay, so someone the file's owner shared it with keeps it.
async fn share_files(
    state: &Arc<State>,
    drive: &access::Drive,
    addresses: &[String],
) -> Result<()> {
    let owner = &drive.owner;
    let tree = access::tree_for(state, owner).await?;
    let targets = tree.targets();
    let account = owner.connection.account.email.to_lowercase();
    let wanted: BTreeSet<String> = addresses
        .iter()
        .map(|email| email.to_lowercase())
        .filter(|email| *email != account)
        .collect();
    let made = owner
        .read(state, |db, owner| db.documents_shared_files(&owner.key.dsp))
        .await?;
    share_missing(state, drive, &targets, &wanted, &made).await?;
    take_back_files(state, drive, &targets, &wanted, made).await
}

/// Shares each file in `targets` with each address in `wanted` that has it neither through a
/// share in `made` nor from anyone else.
async fn share_missing(
    state: &Arc<State>,
    drive: &access::Drive,
    targets: &BTreeSet<String>,
    wanted: &BTreeSet<String>,
    made: &[SharedFile],
) -> Result<()> {
    let owner = &drive.owner;
    for file in targets {
        let missing: Vec<&String> = wanted
            .iter()
            .filter(|email| {
                !made
                    .iter()
                    .any(|shared| &shared.file == file && &shared.email == *email)
            })
            .collect();
        if missing.is_empty() {
            continue;
        }
        // Admitted first: what Google refuses below only passes the file over, and a grant no
        // longer current must end the sharing instead.
        owner.admit(state).await?;
        // Its owner may not let the account see who has it, or share it on.
        let Ok(shares) = drive.google.shares(&drive.access, file).await else {
            continue;
        };
        for email in missing {
            let has = shares.iter().any(|share| {
                share
                    .email_address
                    .as_deref()
                    .is_some_and(|other| other.eq_ignore_ascii_case(email))
            });
            if has {
                continue;
            }
            // Admitted first, as above: what Google refuses only passes the address over.
            owner.admit(state).await?;
            let share = match drive.google.share(&drive.access, file, email).await {
                Ok(Ok(share)) => share,
                Err(error) if error.code == "google_connection_broken" => return Err(error),
                _ => continue,
            };
            // Kept at once, so a share Dispatch made is always one it can take back: one it
            // couldn't keep is taken back now.
            let shared = SharedFile {
                file: file.clone(),
                email: email.clone(),
                share,
            };
            let kept = shared.clone();
            if let Err(error) = owner
                .run_finished(state, move |db, owner| {
                    db.save_documents_shared_file(&owner.key.dsp, &kept)
                })
                .await
            {
                // Existing compensation is attempted only while the original grant remains
                // current. Never use a replacement grant to undo an old external effect.
                drive
                    .google
                    .unshare(&drive.access, &shared.file, &shared.share)
                    .await?;
                return Err(error);
            }
        }
    }
    Ok(())
}

/// Takes back each share in `made` whose file is no longer in `targets`, or whose address is
/// no longer in `wanted`.
async fn take_back_files(
    state: &Arc<State>,
    drive: &access::Drive,
    targets: &BTreeSet<String>,
    wanted: &BTreeSet<String>,
    made: Vec<SharedFile>,
) -> Result<()> {
    let owner = &drive.owner;
    for shared in made {
        if targets.contains(&shared.file) && wanted.contains(&shared.email) {
            continue;
        }
        // Admitted first, as above: a busy Google only leaves the share for the next sync.
        owner.admit(state).await?;
        match drive
            .google
            .unshare(&drive.access, &shared.file, &shared.share)
            .await
        {
            // Taken back, or the account no longer reaches the file to take it back.
            Ok(()) => {}
            Err(error) if error.code == "documents_item_not_found" => {}
            Err(error) if error.code == "google_connection_broken" => return Err(error),
            // Google may be busy: it's kept, and the next sync tries again.
            Err(_) => continue,
        }
        owner
            .run_finished(state, move |db, owner| {
                db.remove_documents_shared_file(&owner.key.dsp, &shared)
            })
            .await?;
    }
    Ok(())
}

/// Emails a member how to link a Google account, so the folder can be shared with them. A
/// message that can't be queued is noted in the log: sharing went on without it.
fn email(db: &Store, dsp: &str, user: &str, name: &str, origin: &str, dev: bool) {
    let url = format!("{origin}/#dsp/{dsp}/documents");
    let lines = [
        format!(
            "{name} keeps its team's folders, Docs and Sheets in Google Drive, through Dispatch."
        ),
        concat!(
            "Your Dispatch email isn't a Google account, so you can't open your team's ",
            "Documents yet."
        )
        .to_owned(),
        concat!(
            "Open Documents and link a Google account: any Gmail address works, or make a ",
            "free Google account with the email you already use. You keep signing in to ",
            "Dispatch as you do now."
        )
        .to_owned(),
    ];
    let paragraphs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let subject = format!("Link a Google account to edit Documents at {name}");
    let mail = templates::notice(&templates::Notice {
        origin,
        dev,
        subject: &subject,
        preheader: "Link a Google account to edit your team's Docs and Sheets.",
        heading: "Link a Google account",
        paragraphs: &paragraphs,
        action: Some(("Open Documents", &url)),
        note: "It takes a minute. You only do it once.",
        footer: "You're getting this because your DSP uses Documents in Dispatch.",
    });
    if let Err(error) = db.email_member(dsp, user, GOOGLE_ACCOUNT_MAIL, &mail) {
        observability::event(
            "warn",
            "documents_mail_skipped",
            json!({"error": error.code}),
        );
    }
}

/// How the folder is shared with the member asking: pending until Documents first asks
/// Google, a moment after they're given Use Documents. The platform owner isn't one of the
/// DSP's members, so the folder is never shared with them.
pub fn mine(db: &Store, c: &Context) -> Result<Option<MySharing>> {
    if c.acting.platform_owner {
        return Ok(None);
    }
    let person = db
        .documents_people(&c.dsp.id)?
        .into_iter()
        .find(|person| person.user == c.actor());
    let Some(person) = person else {
        return Ok(Some(MySharing {
            state: SharingState::Pending,
            email: c.acting.email.clone(),
            linked: false,
        }));
    };
    Ok(Some(MySharing {
        state: match person.sharing {
            Sharing::Shared if moving(&person) => SharingState::Pending,
            Sharing::Shared => SharingState::Shared,
            Sharing::NeedsAccount => SharingState::NeedsAccount,
            Sharing::Refused(_) => SharingState::Refused,
        },
        email: person
            .shared
            .map(|(email, _)| email)
            .or_else(|| person.linked.clone())
            .unwrap_or_else(|| c.acting.email.clone()),
        linked: person.linked.is_some(),
    }))
}

/// Shares the folder now, rather than within the minute, for a member Documents hasn't asked
/// Google about yet: unless it's already sharing for the DSP.
pub fn nudge(state: &Arc<State>, dsp: &str, generation: String) {
    let (state, dsp) = (Arc::clone(state), dsp.to_owned());
    tokio::spawn(async move {
        let Ok(owner) = grant::capture(&state, &dsp, Some(generation)).await else {
            return;
        };
        let Ok(_held) = Arc::clone(&owner.mirror.sharing).try_lock_owned() else {
            return;
        };
        if let Err(error) = sync_held(&state, &owner).await {
            observability::event(
                "warn",
                "documents_share_failed",
                json!({"error": error.code}),
            );
        }
    });
}
/// Every callback retains the grant that requested sharing, including while queued.
pub(super) fn share_soon(state: &Arc<State>, owner: &Grant) {
    let (state, owner) = (Arc::clone(state), owner.clone());
    tokio::spawn(async move {
        if let Err(error) = sync_for(&state, &owner).await {
            observability::event(
                "warn",
                "documents_share_failed",
                json!({"error": error.code}),
            );
        }
    });
}

/// A link sign-in's state names the DSP, then says it links a member's own account, and
/// whether they started on Settings' Connections rather than Documents.
const LINK: &str = ".link.";
const FROM_SETTINGS: &str = ".link.settings.";
pub fn is_link(sign_in: &str) -> bool {
    sign_in.contains(LINK)
}
/// Whether Google sends the browser back to Documents: for a member who linked their account
/// from there. Every other sign-in started on Settings' Connections.
pub fn back_to_documents(sign_in: &str) -> bool {
    is_link(sign_in) && !sign_in.contains(FROM_SETTINGS)
}
/// Starts a member's sign-in with Google to link their own account, from Settings'
/// Connections or else from Documents, at the address `site`.
pub fn start_link(
    db: &Store,
    c: &Context,
    site: &Site,
    from_settings: bool,
) -> Result<GoogleSignIn> {
    let google = Google::of(&db.config)?;
    let link = if from_settings { FROM_SETTINGS } else { LINK };
    let named = google::sign_in_of(&c.dsp.id, site);
    let state = format!("{named}{link}{}", crypto::token()?);
    let verifier = crypto::token()?;
    db.start_documents_sign_in(&c.dsp.id, c.actor(), &state, &verifier)?;
    Ok(GoogleSignIn {
        url: google.link_url(&db.config.origin, &state, &verifier),
    })
}
/// Finishes it: keeps the address Google proved, and shares the folder with it.
pub async fn finish_link(
    state: &Arc<State>,
    c: Context,
    access: Dsp,
    sign_in: String,
    code: String,
) -> Result<Option<MySharing>> {
    ensure(is_link(&sign_in), "documents_connect_expired", 409)?;
    let (dsp, actor) = (c.dsp.id.clone(), c.actor().to_owned());
    let verifier = state
        .write(Changes::Everything, move |db| {
            db.finish_documents_sign_in(&dsp, &actor, &sign_in)
        })
        .await?;
    let owner = grant::capture_member(state, c, access, None).await?;
    let google = Google::of(&state.config)?;
    let email = google
        .linked_email(&state.config.origin, &code, &verifier)
        .await?;
    let c = owner
        .run_member(state, move |db, c| {
            db.link_documents_google(&c.dsp.id, c.actor(), &email)?;
            c.audit(db, "documents.linked", &email)?;
            Ok(c)
        })
        .await?;
    sync_for(state, &owner).await?;
    owner.read(state, move |db, _| mine(db, &c)).await
}

#[cfg(test)]
#[path = "../tests/backend/team.rs"]
mod tests;
