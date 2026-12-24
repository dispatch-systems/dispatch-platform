//! How the bot renews a workspace's token: Slack honours each refresh token once, so a token is
//! renewed as it nears its end and kept at once, and a token with time left, or one another call
//! has renewed since Slack refused it, is used as it is. A bot with a deadline starts no call
//! past it, and none starts for a DSP disabled while the bot waited Slack out.
use super::*;
use crate::backend::fixture;
use dispatch_core::{Changes, Code, testing};

const TEAM: &str = "T0FIXTURE1";

/// A platform with one DSP, its server's state, and the bot in the DSP's workspace `TEAM`.
fn bot() -> (impl Drop, Arc<State>, Bot) {
    crate::backend::support::install();
    let (root, store, dsp) = testing::bootstrapped();
    let config = store.config.clone();
    drop(store);
    let state = State::new(config).unwrap();
    let bot = Bot::new(&state, &dsp, TEAM);
    (root, state, bot)
}
/// Keeps fixture tokens for the workspace that expire `in_ms` from now.
async fn kept_until(bot: &Bot, in_ms: i64) -> Tokens {
    let tokens = Tokens {
        access: format!("fixture-access:{TEAM}:first"),
        refresh: Some(format!("fixture-refresh:{TEAM}:first")),
        expires_at: Some(now() + in_ms),
    };
    let (dsp, kept) = (bot.dsp.clone(), tokens.clone());
    bot.state
        .write(Changes::Everything, move |db| {
            db.save_slack_tokens(&dsp, TEAM, &kept)
        })
        .await
        .unwrap();
    tokens
}
async fn stored(bot: &Bot) -> Tokens {
    let dsp = bot.dsp.clone();
    bot.state
        .read(move |db| db.slack_tokens(&dsp, TEAM))
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_token_is_renewed_as_it_nears_its_end_and_kept_and_never_twice() {
    let (_root, _state, bot) = bot();
    // Two hours left: used as it is.
    let lasting = kept_until(&bot, 2 * 60 * 60 * 1000).await;
    assert_eq!(bot.token().await.unwrap(), lasting.access);

    // Within the hour before the next check: renewed, and the new pair kept.
    let first = kept_until(&bot, 30 * 60 * 1000).await;
    let renewed = bot.token().await.unwrap();
    assert_ne!(renewed, first.access);
    let kept = stored(&bot).await;
    assert_eq!(kept.access, renewed);
    assert_ne!(kept.refresh, first.refresh);
    // Renewed, it lasts: the next call uses it as it is.
    assert_eq!(bot.token().await.unwrap(), renewed);
    // A call Slack refused with the token from before is given the renewed one.
    assert_eq!(bot.instead_of(&first.access).await.unwrap(), renewed);
    assert_eq!(stored(&bot).await, kept);
    // One Slack refused with the token kept now is renewed, though it has time left.
    assert_ne!(bot.instead_of(&renewed).await.unwrap(), renewed);
}

// Fixture mode answers each method Dispatch calls, Slack's own or an integration's from its
// declaration, whichever feature's it is; one nothing answers fails, so a new call no fixture
// answers shows in a test or a preview rather than passing as if Slack agreed.
#[tokio::test]
async fn a_method_no_fixture_answers_fails_and_an_integration_answers_its_own() {
    let (_root, _state, bot) = bot();
    kept_until(&bot, 2 * 60 * 60 * 1000).await;
    let asked = serde_json::json!({"channel": "C0FIXGENERAL"});
    let error = bot.call("reactions.add", &asked).await.unwrap_err();
    assert_eq!(error.code, "slack_fixture_unanswered");
    let answered = bot.call("listening.ping", &asked).await.unwrap();
    assert_eq!(answered["team"], TEAM);
}

#[tokio::test]
async fn a_bot_with_a_deadline_starts_no_call_past_it() {
    let (_root, state, bot) = bot();
    kept_until(&bot, 2 * 60 * 60 * 1000).await;
    let post = serde_json::json!({"channel": "D0DEADLINE", "text": "Running late"});
    let late = Bot::new(&state, &bot.dsp, TEAM).until(now());
    let refused = late.call("chat.postMessage", &post).await.unwrap_err();
    assert!(refused.is(kit::PAST_DEADLINE));
    assert!(fixture::posted(TEAM, "D0DEADLINE").is_empty());
    let in_time = Bot::new(&state, &bot.dsp, TEAM).until(now() + 60_000);
    in_time.call("chat.postMessage", &post).await.unwrap();
    assert_eq!(fixture::posted(TEAM, "D0DEADLINE").len(), 1);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_call_slack_slowed_is_tried_again_only_while_the_dsp_is_active() {
    let (_root, state, bot) = bot();
    kept_until(&bot, 2 * 60 * 60 * 1000).await;
    let post = serde_json::json!({"channel": "D0SLOWED", "text": "On my way"});
    // Slack asks the bot to wait five seconds: it waits, and posts.
    fixture::slow_down(TEAM, "D0SLOWED", 5);
    bot.call("chat.postMessage", &post).await.unwrap();
    assert_eq!(fixture::posted(TEAM, "D0SLOWED").len(), 1);
    // Disabled while the bot waits: it posts nothing more.
    fixture::slow_down(TEAM, "D0SLOWED", 5);
    let waiting = Bot::new(&state, &bot.dsp, TEAM);
    let calling = tokio::spawn(async move { waiting.call("chat.postMessage", &post).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    let dsp = bot.dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            testing::set_dsp_status(db, &dsp, "suspended")
        })
        .await
        .unwrap();
    let refused = calling.await.unwrap().unwrap_err();
    assert!(refused.is(Code::DspUnavailable));
    assert_eq!(fixture::posted(TEAM, "D0SLOWED").len(), 1);
}

#[tokio::test]
async fn a_throttled_background_open_returns_to_the_queue_and_leaves_known_channels_ready() {
    let (_root, state, bot) = bot();
    kept_until(&bot, 2 * 60 * 60 * 1000).await;
    let other = Bot::new(&state, &bot.dsp, TEAM).until(now() + 60_000);
    let opening = json!({"channel": "D0QUEUEDOPEN", "users": "U1"});
    let queued = Bot::new(&state, &bot.dsp, TEAM).patient();
    fixture::slow_down(TEAM, "D0QUEUEDOPEN", 90);
    let before = now();
    let error = queued
        .call("conversations.open", &opening)
        .await
        .unwrap_err();
    assert!(error.is(kit::RATE_LIMITED));
    assert!(Bot::cooldown_until(&bot.dsp, TEAM, "conversations.open").unwrap() >= before + 89_000);
    let error = queued
        .call("conversations.open", &json!({"users": "U2"}))
        .await
        .unwrap_err();
    assert!(error.is(kit::RATE_LIMITED));
    assert!(Bot::cooldown_until(&bot.dsp, TEAM, "chat.postMessage").is_none());
    let post = json!({"channel": "D0QUEUEDREADY", "text": "Ready"});
    other.call("chat.postMessage", &post).await.unwrap();
}

#[tokio::test]
async fn a_long_retry_after_applies_to_other_bots_but_only_for_that_method() {
    let (_root, state, bot) = bot();
    kept_until(&bot, 2 * 60 * 60 * 1000).await;
    let other = Bot::new(&state, &bot.dsp, TEAM).until(now() + 60_000);
    let opening = json!({"channel": "D0OPENLIMIT", "users": "U1"});
    fixture::slow_down(TEAM, "D0OPENLIMIT", 180);
    let before = now();
    let error = bot.call("conversations.open", &opening).await.unwrap_err();
    assert!(error.is(kit::RATE_LIMITED));
    assert!(Bot::cooldown_until(&bot.dsp, TEAM, "conversations.open").unwrap() >= before + 179_000);
    let error = other
        .call("conversations.open", &json!({"users": "U2"}))
        .await
        .unwrap_err();
    assert!(error.is(kit::RATE_LIMITED));
    assert!(Bot::cooldown_until(&bot.dsp, TEAM, "chat.postMessage").is_none());
    let post = json!({"channel": "D0OTHERLIMIT", "text": "Ready"});
    other.call("chat.postMessage", &post).await.unwrap();
    fixture::slow_down(TEAM, "D0LIMITPOST", 180);
    let post = json!({"channel": "D0LIMITPOST", "text": "Wait"});
    assert!(
        other
            .call("chat.postMessage", &post)
            .await
            .unwrap_err()
            .is(kit::RATE_LIMITED)
    );
    let post = json!({"channel": "D0ANOTHERLIMIT", "text": "Wait too"});
    assert!(
        bot.call("chat.postMessage", &post)
            .await
            .unwrap_err()
            .is(kit::RATE_LIMITED)
    );
    assert!(fixture::posted(TEAM, "D0ANOTHERLIMIT").is_empty());
}

/// Model two runs that finish DM preparation at different times, including a pause
/// long enough to exhaust any slots reserved in advance.
#[tokio::test(start_paused = true)]
async fn overlapping_runs_space_every_background_dm_from_the_actual_start() {
    use tokio::time::{Instant, sleep};
    for people in [80, 200, 500] {
        let team = format!("batch-{people}");
        let team = team.as_str();
        let send = |first| async move {
            let mut starts = Vec::new();
            for user in (first..people).step_by(2) {
                let gate = pacing::gate("runs", team, "chat.postMessage");
                let channel = format!("D{user}");
                if user % 41 == 0 {
                    sleep(Duration::from_secs(7)).await;
                }
                let mut calls = gate
                    .turn(Some(&channel), true, WAITED_PATIENTLY, false)
                    .await
                    .unwrap();
                calls.started(Some(&channel), true);
                starts.push(Instant::now());
            }
            starts
        };
        let (mut starts, others) = tokio::join!(send(0), send(1));
        starts.extend(others);
        starts.sort_unstable();
        assert_eq!(starts.len(), people);
        assert!(
            starts
                .windows(2)
                .all(|pair| pair[1] - pair[0] >= Duration::from_secs(2))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_goes_first_after_cooldown_and_the_backlog_cannot_burst() {
    use tokio::time::Instant;
    let dsp = "recovery";
    let team = "limited";
    let gate = pacing::gate(dsp, team, "chat.postMessage");
    let start = Instant::now();
    gate.slow(Duration::from_secs(15));
    let send = |at: &'static str, channel: &'static str, background: bool| async move {
        let gate = pacing::gate(dsp, at, "chat.postMessage");
        let mut calls = gate
            .turn(Some(channel), background, WAITED, false)
            .await
            .unwrap();
        calls.started(Some(channel), background);
        Instant::now()
    };
    let (first, reply, second, healthy) = tokio::join!(
        biased;
        send(team, "D1", true),
        send(team, "D1", false),
        send(team, "D1", true),
        send("other", "D1", true),
    );
    assert!(healthy < reply);
    assert!(reply - start >= Duration::from_secs(15));
    let (earliest, latest) = (first.min(second), first.max(second));
    assert!(earliest - reply >= Duration::from_secs(1));
    assert!(latest - earliest >= Duration::from_secs(2));
    assert!(Bot::cooldown_until(dsp, team, "chat.postMessage").is_none());
}
