//! Posting to a member's direct message with the app: opening it, a message as Slack is asked to
//! post it, and finding one posted before by the metadata it carries. An answer (`reply`) and what
//! waits in the background (`delivery`) both go out through it.
use crate::{
    api::types::MessageGif,
    backend::{
        gifs::{self, Sending},
        model,
        slack::{sender::Identity, text},
    },
};
use dispatch_core::{Error, Result};
use dispatch_slack::kit::Bot;
use serde_json::{Value, json};
use std::time::Duration;

/// The methods that post a message and open a direct message, each paced on its own.
pub(crate) const POST: &str = "chat.postMessage";
pub(crate) const OPEN: &str = "conversations.open";

/// The direct message the app has with the member `user` of the bot's workspace, as Slack opens
/// it.
pub(crate) async fn opened(bot: &Bot, user: &str) -> Result<String> {
    let answer = bot.call(OPEN, &json!({"users": user})).await?;
    answer["channel"]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::new("slack_refused", 502))
}
/// What a post carries, as Slack's message metadata, to be found again by: the kind of post
/// `event`, and the ID `id` of what it posts.
pub(crate) fn tag(event: &str, id: &str) -> Value {
    json!({"event_type": event, "event_payload": {"message": id}})
}
/// The `ts` of the post tagged as the kind `event` of `id` in the direct message `channel`,
/// posted since `since` (a minute before, for clocks that differ), if it's there: every page
/// Slack has of them is read until it's found.
pub(crate) async fn posted(
    bot: &Bot,
    channel: &str,
    event: &str,
    id: &str,
    since: i64,
) -> Result<Option<String>> {
    let mut cursor = Value::Null;
    loop {
        let page = bot
            .call(
                "conversations.history",
                &json!({"channel": channel, "oldest": model::ts(since - 60_000),
                    "include_all_metadata": true, "limit": 200, "cursor": cursor}),
            )
            .await?;
        let found = page["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|post| {
                post["metadata"]["event_type"] == event
                    && post["metadata"]["event_payload"]["message"] == id
            })
            .and_then(|post| post["ts"].as_str().map(str::to_owned));
        if found.is_some() {
            return Ok(found);
        }
        cursor = match page["response_metadata"]["next_cursor"].as_str() {
            Some(next) if !next.is_empty() => json!(next),
            _ => return Ok(None),
        };
    }
}
/// What `chat.postMessage` is asked in the direct message `channel`: what was written, as
/// written, with the photos `shown` (each by its ID, Slack's ID of it and its name), under
/// `identity`.
pub(crate) fn message(
    channel: &str,
    written: &str,
    shown: &[(String, String, String)],
    identity: &Identity,
) -> Value {
    let mut args = json!({
        "channel": channel,
        "text": if written.is_empty() {
            shown.iter().map(|(_, _, name)| text::escaped(name)).collect::<Vec<_>>().join(", ")
        } else {
            text::escaped(written)
        },
        "username": identity.name,
        "icon_url": identity.icon,
        // As written: Slack's markup, as `*` for bold, isn't read in it.
        "mrkdwn": false,
        "unfurl_links": false,
    });
    if !shown.is_empty() {
        args["blocks"] = blocks(written, shown);
    }
    args
}
/// `args`, a message's, with `gif` in it, after what was `written`: shown as an image from
/// KLIPY's address, which Slack fetches, or, sending links, that address after it.
pub(crate) fn with_gif(args: &mut Value, written: &str, gif: &MessageGif) {
    match gifs::SENDING {
        Sending::File => {
            let shown = gifs::shared(gif);
            let alt = if gif.title.is_empty() {
                "GIF"
            } else {
                &gif.title
            };
            let mut blocks = Vec::new();
            if !written.is_empty() {
                blocks.push(
                    json!({"type": "section", "text": {"type": "plain_text", "text": written}}),
                );
            }
            blocks.push(json!({"type": "image", "image_url": shown.url, "alt_text": alt}));
            args["text"] = json!(if written.is_empty() {
                text::escaped(alt)
            } else {
                text::escaped(written)
            });
            args["blocks"] = Value::Array(blocks);
        }
        Sending::Link => args["text"] = json!(text::escaped(&gifs::linked(written, gif))),
    }
}
/// A message's blocks, for one with photos: what was written, as written, then each photo, by
/// Slack's ID of it.
fn blocks(written: &str, shown: &[(String, String, String)]) -> Value {
    let mut blocks = Vec::new();
    if !written.is_empty() {
        blocks.push(json!({"type": "section", "text": {"type": "plain_text", "text": written}}));
    }
    for (_, slack_id, name) in shown {
        blocks.push(json!({"type": "image", "slack_file": {"id": slack_id}, "alt_text": name}));
    }
    Value::Array(blocks)
}
/// Posts a message as the bot. Slack may not show a photo just uploaded until it has looked at
/// it, so one with photos is tried again, twice, a second apart, when Slack refuses it.
pub(crate) async fn post(bot: &Bot, args: &Value, photos: bool) -> Result<Value> {
    let mut tries = 0;
    loop {
        match bot.call(POST, args).await {
            Err(error) if photos && error.code == "slack_refused" && tries < 2 => {
                tries += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            answer => return answer,
        }
    }
}
