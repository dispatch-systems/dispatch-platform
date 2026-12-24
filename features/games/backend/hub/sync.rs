//! Keeping the hub told how each DSP is. Each minute works out what it would be told of every DSP
//! that has had Games on, and says only what differs from what it last took, or was taken a day
//! ago: so a hub that was down, or a message or its answer lost, needs nothing else.
use super::{
    Hub, Person,
    calls::{Call, UNREACHABLE},
    storage::HubStore,
};
use dispatch_core::{
    Changes, Error, Result, State,
    accounts::api::types::Dsp,
    db::Store,
    foundation::{config::Site, crypto, observability},
    manifest::{Maintenance, Upkeep},
    server::admission::{KeyedTurn, KeyedTurns, Origins},
};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::{BTreeSet, HashSet},
    sync::{Arc, LazyLock},
    time::Duration,
};

pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: |state, _| -> Upkeep {
        Box::pin(async move {
            if let Some(hub) = Hub::of(&state.config) {
                pass(&state, &hub).await;
            }
        })
    },
};

/// How long the hub has to answer what no page waits for.
const UPKEEP_WAITS: Duration = Duration::from_secs(10);

/// Each DSP is told of one message at a time, so the hub never takes an older one last.
static TURNS: LazyLock<KeyedTurns> = LazyLock::new(|| {
    KeyedTurns::new(Origins {
        full: "games_hub_turns_full",
        closed: "games_hub_turns_closed",
        poisoned: "games_hub_turns_poisoned",
        key_timeout: "games_hub_turns_key_timeout",
    })
});
/// The turn to tell the hub of `dsp`, once it has answered whatever it's being told of it.
pub(super) async fn turn(dsp: &str, most: Duration) -> Result<KeyedTurn> {
    tokio::time::timeout(most, TURNS.enter(dsp.to_owned()))
        .await
        .map_err(|_| Error::busy("games_hub_turns_timeout"))?
}

/// Tells the hub what has changed. One that doesn't answer is left until the next pass.
pub(super) async fn pass(state: &Arc<State>, hub: &Hub) {
    let told = async {
        let (codes, dsps) = state.read(standing).await?;
        tell_codes(state, hub, codes).await?;
        for dsp in dsps {
            let told = async {
                let turn = turn(&dsp, UPKEEP_WAITS).await?;
                tell(state, hub, &dsp, turn, UPKEEP_WAITS).await
            };
            match told.await {
                Err(error) if error.code == UNREACHABLE => return Err(error),
                // One DSP's trouble isn't the others'.
                Err(error) => failed(Some(&dsp), &error),
                Ok(_) => {}
            }
        }
        Ok(())
    };
    if let Err(error) = told.await {
        failed(None, &error);
    }
}
/// Logs what Dispatch itself failed at: what the hub did is logged where it's called.
fn failed(dsp: Option<&str>, error: &Error) {
    if !error.code.starts_with("games_hub_") {
        observability::event(
            "error",
            "games_hub_sync_failed",
            json!({"dspId": dsp, "error": error.code}),
        );
    }
}

/// Every DSP's short code, and the DSPs the hub is told of: those with Games on, and those it was
/// told of before.
fn standing(db: &Store) -> Result<(BTreeSet<String>, Vec<String>)> {
    let mut codes = BTreeSet::new();
    let mut dsps = Vec::new();
    let mut told = HashSet::new();
    for (dsp, gone) in db.hub_dsps()? {
        if gone {
            dsps.push(dsp);
        } else {
            told.insert(dsp);
        }
    }
    for id in db.kept_dsps()? {
        let dsp = db.find_dsp(&id)?;
        if dsp.environment != db.config.environment {
            continue;
        }
        let Some(code) = &dsp.code else { continue };
        codes.insert(code.to_ascii_uppercase());
        if told.contains(&id) || db.feature_enabled(&id, "games")? {
            dsps.push(id);
        }
    }
    Ok((codes, dsps))
}

async fn tell_codes(state: &Arc<State>, hub: &Hub, codes: BTreeSet<String>) -> Result<()> {
    let body = json!({"codes": codes}).to_string();
    let said = crypto::sha(&body);
    if state
        .read(|db| db.hub_codes())
        .await?
        .is_some_and(|taken| taken.holds(&said))
    {
        return Ok(());
    }
    state
        .write(Changes::Nothing, |db| db.hub_telling_codes())
        .await?;
    hub.call(Call::Codes, None, body, UPKEEP_WAITS).await?;
    state
        .write(Changes::Nothing, move |db| db.hub_took_codes(&said))
        .await
}

/// Tells the hub how `dsp` is in the `turn` to, unless it has already taken that, waiting `most`
/// for its answer. Answers the turn: until it's dropped, the hub is told nothing else of the DSP.
pub(super) async fn tell(
    state: &Arc<State>,
    hub: &Hub,
    dsp: &str,
    turn: KeyedTurn,
    most: Duration,
) -> Result<KeyedTurn> {
    let at = dsp.to_owned();
    if state.read(move |db| saying(db, &at)).await?.is_none() {
        return Ok(turn);
    }
    // Worked out again in the write that keeps it's being told, so nothing changes in between.
    let at = dsp.to_owned();
    let saying = state
        .write(Changes::Nothing, move |db| {
            let saying = saying(db, &at)?;
            if saying.is_some() {
                db.hub_telling(&at)?;
            }
            Ok(saying)
        })
        .await?;
    let Some(Saying {
        body,
        said,
        gone,
        named,
        left,
    }) = saying
    else {
        return Ok(turn);
    };
    let answer = hub
        .call(Call::Sync, Some(dsp), body, most)
        .await?
        .unwrap_or_default();
    let answered = answer["state"].as_str().unwrap_or_default().to_owned();
    let at = dsp.to_owned();
    state
        .write(Changes::Nothing, move |db| {
            if gone {
                db.hub_ended(&at)?;
            } else {
                db.hub_took(&at, &said, &named, &left, &answered)?;
            }
            // Kept until here even if whoever asked has left.
            Ok(turn)
        })
        .await
}

/// What the hub is to be told of a DSP.
#[derive(Default)]
struct Saying {
    body: String,
    /// The body's hash.
    said: String,
    /// Whether the DSP is deleted, and this the last the hub hears of it.
    gone: bool,
    /// The members it names, and those who opened the hub before and no longer may.
    named: Vec<String>,
    left: Vec<String>,
}
#[derive(Serialize)]
struct Named {
    id: String,
    #[serde(flatten)]
    person: Person,
}

/// What the hub is to be told of `dsp` now: nothing where it holds that already.
fn saying(db: &Store, dsp: &str) -> Result<Option<Saying>> {
    let taken = db.hub_dsp(dsp)?;
    if let Some((_, true)) = taken {
        return Ok(Some(Saying {
            body: json!({"dsp": {"id": dsp}, "gone": true}).to_string(),
            gone: true,
            ..Saying::default()
        }));
    }
    let dsp = db.find_dsp(dsp)?;
    let Some(code) = &dsp.code else {
        return Ok(None);
    };
    let on = db.feature_enabled(&dsp.id, "games")?;
    let mut left: BTreeSet<_> = db.hub_members(&dsp.id)?.into_iter().collect();
    let members = playing(db, &dsp, code, on, &left)?;
    let named: Vec<_> = members.iter().map(|each| each.id.clone()).collect();
    for each in &named {
        left.remove(each);
    }
    let body = json!({
        "dsp": {
            "id": dsp.id,
            "code": code.to_ascii_uppercase(),
            "name": dsp.name,
            "station": db.profile(&dsp.id)?.station_code,
            "home": db.config.dsp_url(code),
        },
        "on": on,
        "members": members,
    })
    .to_string();
    let said = crypto::sha(&body);
    if taken.is_some_and(|(taken, _)| taken.holds(&said)) {
        return Ok(None);
    }
    Ok(Some(Saying {
        body,
        said,
        gone: false,
        named,
        left: left.into_iter().collect(),
    }))
}

/// Those of `opened` who may still open the hub from the DSP. While the DSP is disabled or its Games
/// are off nobody may, and the hub keeps whoever is still one of its people.
fn playing(
    db: &Store,
    dsp: &Dsp,
    code: &str,
    on: bool,
    opened: &BTreeSet<String>,
) -> Result<Vec<Named>> {
    if opened.is_empty() {
        return Ok(Vec::new());
    }
    let site = Site::Dsp(code.to_owned());
    let asked = on && db.serves(dsp);
    let mut playing = Vec::new();
    for row in db.members(&dsp.id)? {
        let id = row.user_id.clone();
        // At the platform's address they are who its owner acts as there.
        let may = |site| db.may(&id, site, &dsp.id, "games.play");
        if opened.contains(&id) && (!asked || may(&site)? || may(&Site::Admin)?) {
            playing.push(Named {
                id,
                person: row.into(),
            });
        }
    }
    Ok(playing)
}
