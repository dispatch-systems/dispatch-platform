//! The texts Dispatch has for a phone to send, waited on, and how each attempt at them went.
use super::{
    access::{Caller, Phone, checked_in},
    health,
    pairing::VERSION_MOST,
};
use crate::api::types::GifVersion;
use crate::backend::{
    gifs::{self, Sending},
    phone::{
        self,
        app::{self, App},
        live,
        model::{EXPIRY_MS, ID_MOST, Status, Text, WANT_MS},
        storage::{
            AppVersion, Device, DeviceStore, FileStore, MOST_TEXTS, PhoneContactStore,
            SAVE_WAIT_MS, Saving, StatusReport, TextStore,
        },
    },
    storage::DOMAIN,
    texts::filing,
};
use dispatch_core::{
    Error, Result, State,
    db::{Store, now},
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, query_number},
        route::Grant,
    },
};
use serde::Serialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

/// How long a phone waiting on its outbox waits before it's answered with nothing.
const WAIT: Duration = Duration::from_secs(20);
// Ordinary page and video waits can depend on phones receiving work. Keep their admission
// separate so those waits cannot consume the phones' own bounded capacity.
static WAITING: Semaphore = Semaphore::const_new(128);
// Queued idle admission is bounded separately; ready work still bypasses both gates.
static QUEUED: Semaphore = Semaphore::const_new(128);
/// The most characters a phone may say of why a text failed.
pub(super) const ERROR_MOST: usize = 500;
/// The highest `versionCode` Android takes.
const VERSION_CODE_MOST: usize = 2_100_000_000;

/// The texts Dispatch has for the phone, each to send from its number to `number`, with its
/// pictures to fetch first, never started once it `expires`. A text tried again comes again with a
/// later `attempt`, and a later expiry. With them, the videos the phone keeps that someone is
/// playing, by their IDs, whose bytes it sends; for a phone of a line that keeps its contacts on
/// its phones, the names saved for it to save in its contacts, none for Dispatch Phone's own; and
/// the app's latest version, while the server hands one out, so the app offers to update within a
/// wait.
#[derive(Serialize)]
struct Outbox {
    texts: Vec<Outgoing>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wanted: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contacts: Option<Vec<Contact>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    app: Option<Latest>,
}
/// The app's latest version, and the `versionCode` Android compares.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Latest {
    version: String,
    version_code: u32,
}
impl Latest {
    fn of(app: App) -> Self {
        Self {
            version: app.version,
            version_code: app.version_code,
        }
    }
}
/// A name saved for a number, for the phone to save in its contacts, and when it was saved, which
/// it says back once it has.
#[derive(Serialize)]
struct Contact {
    number: String,
    name: String,
    at: i64,
}
impl Contact {
    fn of(saving: Saving) -> Self {
        Self {
            number: saving.number,
            name: saving.name,
            at: saving.at,
        }
    }
}
#[derive(Serialize)]
struct Outgoing {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    automated: bool,
    id: String,
    number: String,
    body: String,
    files: Vec<OutgoingFile>,
    attempt: i64,
    expires: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    gif: Option<OutgoingGif>,
}
/// A GIF of KLIPY's, which the phone fetches from KLIPY at the largest of its sizes it can send.
#[derive(Serialize)]
struct OutgoingGif {
    name: String,
    versions: Vec<GifVersion>,
}
#[derive(Serialize)]
struct OutgoingFile {
    id: String,
    name: String,
    mime: String,
    size: i64,
}
impl Outgoing {
    fn of((text, attempt): (Text, i64)) -> Self {
        // Its GIF, as a file the phone fetches, or as its link after what was written.
        let (body, gif) = match (text.gif, gifs::SENDING) {
            (Some(gif), Sending::Link) => (gifs::linked(&text.body, &gif), None),
            (gif, _) => (
                text.body,
                gif.map(|gif| OutgoingGif {
                    name: format!("{}.gif", gif.slug),
                    versions: gif.versions,
                }),
            ),
        };
        Self {
            automated: text.automation.is_some(),
            attempt,
            // Waiting, its status last moved as it was queued, or tried again.
            expires: text.status_at.unwrap_or(text.at) + EXPIRY_MS,
            id: text.id,
            number: text.number,
            body,
            gif,
            files: text
                .files
                .into_iter()
                .map(|file| OutgoingFile {
                    id: file.id,
                    name: file.name,
                    mime: file.mime,
                    size: file.size,
                })
                .collect(),
        }
    }
}
/// One authorized read of the work this phone can send and the app it can install.
struct Snapshot {
    texts: Vec<(Text, i64)>,
    outdated: Vec<(Text, i64)>,
    wanted: Vec<String>,
    /// The names for the phone to save, for a phone of a line that keeps its contacts on it.
    contacts: Option<Vec<Saving>>,
    app: Option<App>,
}
impl Snapshot {
    fn read(db: &Store, caller: &Caller) -> Result<Self> {
        let (texts, outdated) = db
            .phones_outbox(&caller.dsp, &caller.device.id)?
            .into_iter()
            .partition(|(text, _)| sendable(text, &caller.device));
        Ok(Self {
            texts,
            outdated,
            wanted: db.phones_wanted(&caller.dsp, &caller.device.id, now() - WANT_MS)?,
            contacts: match caller.device.line {
                Some(_) => Some(db.phones_contact_savings(
                    &caller.dsp,
                    &caller.device.id,
                    now() - SAVE_WAIT_MS,
                )?),
                None => None,
            },
            app: app::latest(&db.config),
        })
    }
}
/// Waits, up to twenty seconds, for texts Dispatch has for the phone, videos it keeps that someone
/// is playing, each handed out once each time it's asked for, or names saved for it to save: checking in, as it does, and noting
/// the app it runs and how it says it stands once either changed.
pub(super) async fn outbox(state: Arc<State>, input: Input, access: Phone) -> Result<Reply> {
    State::polling(waiting(state, input, access)).await
}

async fn waiting(state: Arc<State>, input: Input, access: Phone) -> Result<Reply> {
    v::fields(&input.query, &["version", "versionCode"])?;
    let running = running(&input.query)?;
    let health = health::reported(&input)?;
    let asked = input.clone();
    let shared = state.clone();
    let (mut caller, mut listener, first, until) = state
        .read(move |db| {
            let caller = access.authorize(db, &asked)?;
            // Subscribe under the same read, before taking a snapshot that may enter a wait.
            let listener = live::listen(&shared, &caller.dsp, &caller.device.id);
            let until = tokio::time::Instant::now() + WAIT;
            let first = Snapshot::read(db, &caller)?;
            Ok((caller, listener, first, until))
        })
        .await?;
    let mut first = Some(first);
    if caller.device.noting(now()) {
        first = None;
        let asked = input.clone();
        caller = state
            .run_bookkeeping(move |db| {
                let caller = access.authorize(db, &asked)?;
                phone::seen(db, &caller.dsp, &caller.device, now())?;
                Ok(caller)
            })
            .await?;
    }
    let app = running.filter(|app| !caller.device.runs(app));
    let health = health.filter(|health| caller.device.health.as_ref() != Some(health));
    if app.is_some() || health.is_some() {
        // App capability may change GIF eligibility. Never use a snapshot taken before a write.
        first = None;
        let asked = input.clone();
        state
            .run_scoped(caller.dsp.clone(), DOMAIN, move |db| {
                let caller = access.authorize(db, &asked)?;
                if let Some(app) = &app {
                    db.phones_app_version(&caller.dsp, &caller.device.id, app)?;
                }
                if let Some(health) = &health {
                    db.phones_health(&caller.dsp, &caller.device.id, health)?;
                }
                Ok(())
            })
            .await?;
    }
    let mut slot = WAITING.try_acquire().ok();
    let mut queued = None;
    let admission = WAITING.acquire();
    tokio::pin!(admission);
    let unavailable = || Error::busy("phone_outbox_idle_unavailable");
    // Count the initial snapshot's work toward the wait. After check-in/metadata writes, the
    // wait starts where the fresh probe does.
    let until = if first.is_some() {
        until
    } else {
        tokio::time::Instant::now() + WAIT
    };
    loop {
        let Snapshot {
            texts,
            outdated,
            wanted,
            contacts,
            app,
        } = match first.take() {
            Some(snapshot) => snapshot,
            None => {
                let asked = input.clone();
                state
                    .read(move |db| {
                        let caller = access.authorize(db, &asked)?;
                        Snapshot::read(db, &caller)
                    })
                    .await?
            }
        };
        if !outdated.is_empty() {
            fail_outdated(&state, &input, access, &caller.dsp, outdated).await?;
            continue;
        }
        if !wanted.is_empty() {
            let (asked, handed) = (input.clone(), wanted.clone());
            // Bookkeeping: no cached read depends on when a video was handed out.
            state
                .run_bookkeeping(move |db| {
                    let caller = access.authorize(db, &asked)?;
                    db.phones_handed(&caller.dsp, &handed, now())
                })
                .await?;
        }
        let saving = contacts.as_ref().filter(|savings| !savings.is_empty());
        if let Some(savings) = saving {
            let (asked, handed) = (input.clone(), savings.clone());
            // Bookkeeping, as a video's: no cached read depends on when a name was handed out.
            state
                .run_bookkeeping(move |db| {
                    let caller = access.authorize(db, &asked)?;
                    db.phones_contacts_handed(&caller.dsp, &caller.device.id, &handed, now())
                })
                .await?;
        }
        let ready = !texts.is_empty() || !wanted.is_empty() || saving.is_some();
        if ready || (slot.is_some() && tokio::time::Instant::now() >= until) {
            return Reply::of(&Outbox {
                texts: texts.into_iter().map(Outgoing::of).collect(),
                wanted,
                contacts: contacts.map(|savings| savings.into_iter().map(Contact::of).collect()),
                app: app.map(Latest::of),
            });
        }
        if slot.is_none() {
            if tokio::time::Instant::now() >= until {
                // Observe an already assigned grant before expiring this request. The
                // pinned acquisition keeps its FIFO position through every probe/wake.
                if queued.is_some()
                    && let Ok(Ok(granted)) =
                        tokio::time::timeout_at(until, admission.as_mut()).await
                {
                    slot = Some(granted);
                    drop(queued.take());
                    continue; // Authorization must follow admission, including at expiry.
                }
                return Err(unavailable());
            }
            if queued.is_none() {
                queued = Some(QUEUED.try_acquire().map_err(|_| unavailable())?);
            }
            tokio::select! {
                biased;
                granted = admission.as_mut() => {
                    slot = Some(granted.map_err(|_| unavailable())?);
                    drop(queued.take());
                }
                _ = tokio::time::sleep_until(until) => {}
                _ = listener.changed() => {}
            }
        } else {
            let _ = tokio::time::timeout_at(until, listener.changed()).await;
        }
    }
}

/// The app the phone runs, as its wait says it: `version` and `versionCode` together, or neither,
/// as an app older than that says.
fn running(query: &Value) -> Result<Option<AppVersion>> {
    if query.get("version").is_none() && query.get("versionCode").is_none() {
        return Ok(None);
    }
    Ok(Some(AppVersion {
        version: v::name(query, "version", VERSION_MOST)?,
        version_code: query_number(query, "versionCode", 0, 1, VERSION_CODE_MOST)? as i64,
    }))
}

/// Whether `text` can go from `device`: one with a GIF only from an app that sends one, unless
/// GIFs go as links.
fn sendable(text: &Text, device: &Device) -> bool {
    text.gif.is_none()
        || gifs::SENDING == Sending::Link
        || device
            .app_version_code
            .is_some_and(|code| code >= gifs::RELAY_SENDS_GIFS)
}

/// Fails each of `texts`, with a GIF its phone's app can't send, as the phone would report it.
async fn fail_outdated(
    state: &Arc<State>,
    input: &Input,
    access: Phone,
    dsp: &str,
    texts: Vec<(Text, i64)>,
) -> Result<()> {
    // Made as each is noted, inside the write, so each is timed then.
    let failed = texts.into_iter().map(|(text, attempt)| StatusReport {
        id: text.id,
        attempt,
        status: Status::Failed,
        at: now(),
        error: Some(gifs::OUTDATED.to_owned()),
    });
    noted(state, input, access, dsp, failed).await
}

/// Notes how the texts Dispatch had for the phone went, and files those that moved.
pub(super) async fn statuses(state: Arc<State>, input: Input, access: Phone) -> Result<Reply> {
    v::fields(&input.body, &["statuses"])?;
    let statuses = input.body["statuses"]
        .as_array()
        .filter(|statuses| !statuses.is_empty() && statuses.len() <= MOST_TEXTS)
        .ok_or_else(|| Error::new("invalid_input", 400))?
        .iter()
        .map(reported)
        .collect::<Result<Vec<_>>>()?;
    let caller = checked_in(&state, &input, access).await?;
    noted(&state, &input, access, &caller.dsp, statuses).await?;
    Ok(Reply::ok())
}
/// Notes how each of `reports` went, as the phone reports it, and files those that moved.
async fn noted(
    state: &Arc<State>,
    input: &Input,
    access: Phone,
    dsp: &str,
    reports: impl IntoIterator<Item = StatusReport> + Send + 'static,
) -> Result<()> {
    let asked = input.clone();
    filing::changing(state, dsp, move |db| {
        let caller = access.authorize(db, &asked)?;
        let mut moved = Vec::new();
        for report in reports {
            if db.phones_status(&caller.dsp, &caller.device.id, &report)? {
                moved.push(report.id);
            }
        }
        Ok(((), moved))
    })
    .await
}
/// How one attempt went, as the phone reports it.
fn reported(status: &Value) -> Result<StatusReport> {
    v::fields(status, &["id", "attempt", "status", "at", "error"])?;
    let error = match &status["error"] {
        Value::Null => None,
        _ => Some(v::text(status, "error", 0, ERROR_MOST)?.to_owned()),
    };
    Ok(StatusReport {
        id: v::text(status, "id", 1, ID_MOST)?.to_owned(),
        attempt: v::integer(status, "attempt", 0, i64::MAX)?,
        status: match v::choice(status, "status", &["sent", "delivered", "failed"])? {
            "sent" => Status::Sent,
            "delivered" => Status::Delivered,
            _ => Status::Failed,
        },
        at: v::integer(status, "at", 0, i64::MAX)?,
        error,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/phone/admission.rs"]
mod tests;
