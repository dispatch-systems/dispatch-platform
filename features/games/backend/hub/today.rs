//! How a member's day at the hub goes, for their Home page: asked of the hub, and kept a minute
//! for each member, as is its not answering, so a hub that is down is waited for once a minute.
use super::{Hub, PAGE_WAITS, calls::Call, still};
use crate::api::types::{HubGame, HubToday};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use dispatch_core::{Result, State, accounts::Context, db::Store};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const KEPT: Duration = Duration::from_secs(60);

type Days = HashMap<(String, String), (Instant, HubToday)>;
static DAYS: LazyLock<Mutex<Days>> = LazyLock::new(Mutex::default);
fn days() -> std::sync::MutexGuard<'static, Days> {
    DAYS.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The daily games as whoever `asking` lets in stands in them today, and how their DSP does.
/// Nothing where the hub has no such DSP or doesn't answer.
pub(crate) async fn member(
    state: &Arc<State>,
    hub: &Hub,
    asking: impl Fn(&Store) -> Result<Context> + Clone + Send + 'static,
) -> Result<HubToday> {
    let asks = asking.clone();
    let who = state
        .read(move |db| {
            let c = asks(db)?;
            Ok((c.dsp.id, c.acting.id))
        })
        .await?;
    let day = of(hub, who.clone()).await;
    state.read(still(asking, who)).await?;
    Ok(day)
}
pub(super) async fn of(hub: &Hub, who: (String, String)) -> HubToday {
    if let Some((at, day)) = days().get(&who)
        && at.elapsed() < KEPT
    {
        return day.clone();
    }
    let body = json!({"dsp": who.0, "member": who.1}).to_string();
    let day = hub
        .call(Call::Progress, Some(&who.0), body, PAGE_WAITS)
        .await
        .ok()
        .flatten()
        .map(read)
        .unwrap_or_default();
    let mut days = days();
    days.retain(|_, (at, _)| at.elapsed() < KEPT);
    days.insert(who, (Instant::now(), day.clone()));
    day
}

/// The hub's answer, as far as it is one: a game it draws wrongly is left out.
fn read(mut answer: Value) -> HubToday {
    let games: Vec<HubGame> = match answer["games"].take() {
        Value::Array(games) => games
            .into_iter()
            .filter_map(|game| serde_json::from_value(game).ok())
            .filter(drawn)
            .collect(),
        _ => Vec::new(),
    };
    let count = |name: &str| {
        answer[name]
            .as_u64()
            .and_then(|count| count.try_into().ok())
    };
    HubToday {
        games,
        rank: count("rank"),
        of: count("of").unwrap_or_default(),
    }
}
/// What fixture mode's hub answers.
pub(super) fn made_up() -> Value {
    macro_rules! game {
        ($id:literal, $name:literal, $color:literal, $progress:literal) => {
            json!({
                "id": $id, "name": $name, "color": $color, "progress": $progress,
                "cover": format!("data:image/svg+xml;base64,{}", B64.encode(include_str!(
                    concat!("../../frontend/frames/", $id, "/cover.svg")
                ))),
            })
        };
    }
    json!({
        "games": [
            game!("wordy", "Wordy", "#111827", 100),
            game!("huey", "Huey", "#182238", 100),
            game!("vault", "Vault", "#2055ed", 50),
            game!("categories", "Categories", "#5137ac", 0),
            game!("slice", "Slice", "#ff6f59", 0),
            game!("pin_city", "Pin City", "#0f7f5a", 0),
        ],
        "rank": 3,
        "of": 12,
    })
}
fn drawn(game: &HubGame) -> bool {
    game.progress <= 100
        && game.cover.starts_with("data:image/")
        && game
            .color
            .strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}
