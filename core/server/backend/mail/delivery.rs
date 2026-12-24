use super::PendingMail;
use crate::{
    Changes, Error, Result, State,
    db::s,
    ensure,
    foundation::{
        config::{Config, Mail},
        crypto,
    },
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
/// Messages sent per look at the outbox.
const BATCH: usize = 5;
/// The ticks between two write turns taken with nothing due, to discard what no longer stands:
/// a minute's worth.
const TIDY: u32 = 12;
pub async fn mailer(state: Arc<State>, mut stop: tokio::sync::watch::Receiver<bool>) {
    // The tick brings retries that have come due; a request that queues mail wakes it at once.
    let mut timer = tokio::time::interval(Duration::from_secs(5));
    let mut transport = None;
    let mut ticks = 0;
    loop {
        let woken = tokio::select! {
            _ = crate::cancelled(&mut stop) => break,
            _ = timer.tick() => false,
            _ = state.mail_wake.notified() => true,
        };
        if !state.config.mail_available() {
            continue;
        }
        if transport.is_none() {
            let config = state.config.clone();
            let result = tokio::task::spawn_blocking(move || MailTransport::new(&config.mail))
                .await
                .unwrap_or_else(|_| Err(Error::new("email_transport_task_failed", 500)));
            match result {
                Ok(client) => {
                    super::transport_status(&state, None);
                    transport = Some(client);
                }
                Err(error) => {
                    super::transport_status(&state, Some(&error.code));
                    crate::foundation::observability::event(
                        "error",
                        "mail.transport_failed",
                        json!({"error":error.code,"mode":state.config.mail.mode()}),
                    );
                    continue;
                }
            }
        }
        // A tick only looks, under the lock reads share, and takes its write turn when mail is
        // due or the outbox is to be tidied.
        if !woken {
            ticks += 1;
            if ticks % TIDY != 0 && !state.read(super::any_due).await.unwrap_or(true) {
                continue;
            }
        }
        let pending = state
            .write(Changes::Nothing, |db| super::due(db, BATCH))
            .await;
        let rows = match pending {
            Ok(rows) => rows,
            Err(error) => {
                crate::foundation::observability::event(
                    "error",
                    "mail.queue_failed",
                    json!({"error":error.code}),
                );
                continue;
            }
        };
        // A full batch may have left mail behind: look again at once rather than on the tick.
        // Only when every delivery was recorded, since an unrecorded one is still pending and
        // would be sent again straight away.
        let mut again = rows.len() == BATCH;
        for row in rows {
            if *stop.borrow() {
                again = false;
                break;
            }
            // Its DSP disabled since, it waits until it's enabled; deleted, it's gone.
            let client = transport.as_ref().unwrap().clone();
            let message = row.clone();
            let delivered = match client {
                MailTransport::Capture => state.read(move |db| super::capture(db, &message)).await,
                MailTransport::Cloudflare { client, url, token } => {
                    send(&state, message, move |config, value| {
                        send_by_worker(&client, &url, &token, config, value)
                    })
                    .await
                }
                MailTransport::Smtp { client, from } => {
                    send(&state, message, move |_, value| {
                        send_by_smtp(&client, &from, value)
                    })
                    .await
                }
            };
            let result = match delivered {
                Ok(Some(result)) => result,
                Ok(None) => continue,
                Err(error) => {
                    again = false;
                    crate::foundation::observability::event(
                        "error",
                        "mail.queue_failed",
                        json!({"error":error.code}),
                    );
                    continue;
                }
            };
            let error = result.err().map(|e| e.code);
            crate::foundation::observability::event(
                if error.is_some() { "warn" } else { "info" },
                "mail.delivery",
                json!({"mailId":row.id,"attempt":row.attempts+1,"error":error}),
            );
            if let Err(error) = state
                .write(Changes::Nothing, move |db| {
                    super::record_delivery(db, &row, error.as_deref())
                })
                .await
            {
                again = false;
                crate::foundation::observability::event(
                    "error",
                    "mail.record_failed",
                    json!({"error":error.code}),
                );
            }
        }
        if again {
            state.mail_wake.notify_one();
        }
    }
}
#[derive(Clone)]
enum MailTransport {
    Capture,
    Cloudflare {
        client: reqwest::blocking::Client,
        url: String,
        token: String,
    },
    Smtp {
        client: lettre::SmtpTransport,
        from: String,
    },
}
impl MailTransport {
    fn new(mail: &Mail) -> Result<Self> {
        let error = || Error::new("email_transport_configuration_failed", 503);
        Ok(match mail {
            Mail::Disabled => return Err(error()),
            Mail::Capture => Self::Capture,
            Mail::Cloudflare { url, token } => Self::Cloudflare {
                // HTTP/1.1 without compression, as mail has always been sent; only
                // Cortex reads use HTTP/2 and gzip.
                client: reqwest::blocking::Client::builder()
                    .http1_only()
                    .no_gzip()
                    .user_agent("Dispatch-Mail/1.0")
                    .timeout(Duration::from_secs(15))
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .map_err(|_| error())?,
                url: url.clone(),
                token: token.clone(),
            },
            Mail::Smtp { url, from } => Self::Smtp {
                client: lettre::SmtpTransport::from_url(url)
                    .map_err(|_| error())?
                    .timeout(Some(Duration::from_secs(15)))
                    .build(),
                from: from.clone(),
            },
        })
    }
}
/// Sends the message `row` as `deliver` does, unless it no longer goes: none, or what became of
/// sending it. Development's captures are written by `capture`.
async fn send(
    state: &Arc<State>,
    row: PendingMail,
    deliver: impl FnOnce(&Config, &Value) -> Result<()> + Send + 'static,
) -> Result<Option<Result<()>>> {
    let id = row.id.clone();
    if !state.read(move |db| super::sendable(db, &id)).await? {
        return Ok(None);
    }
    let (config, key) = (state.config.clone(), state.key.clone());
    let result = tokio::task::spawn_blocking(move || {
        let value = crypto::decrypt(&key, &row.id, &row.encrypted_message)?;
        deliver(&config, &value)
    })
    .await;
    Ok(Some(result.unwrap_or_else(|_| {
        Err(Error::new("email_delivery_task_failed", 500))
    })))
}
/// Hands the message `value` to the email Worker at `url`, which sends only its own server's.
fn send_by_worker(
    client: &reqwest::blocking::Client,
    url: &str,
    token: &str,
    config: &Config,
    value: &Value,
) -> Result<()> {
    ensure(
        s(value, "environment") == config.environment.as_str()
            && s(value, "origin") == config.origin,
        "email_environment_mismatch",
        503,
    )?;
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(value)
        .send()
        .map_err(|e| {
            Error::new(
                if e.is_timeout() {
                    "email_timeout"
                } else if e.is_connect() {
                    "email_connection_failed"
                } else {
                    "email_request_failed"
                },
                503,
            )
        })?;
    ensure(
        response.status().is_success(),
        &format!("email_http_{}", response.status().as_u16()),
        503,
    )
}
/// Hands the message `value` to the mail server `client` speaks to. An owner's own message names
/// who it comes from, at what address, and where an answer goes (`Envelope`); every other comes
/// from `automated`, the one address automated email does.
fn send_by_smtp(client: &lettre::SmtpTransport, automated: &str, value: &Value) -> Result<()> {
    use lettre::{
        Transport,
        message::{MultiPart, SinglePart},
    };
    let error = || Error::new("email_delivery_failed", 503);
    let from: lettre::message::Mailbox = match value["from"].as_str() {
        Some(address) => lettre::message::Mailbox::new(
            value["fromName"].as_str().map(str::to_owned),
            address.parse().map_err(|_| error())?,
        ),
        None => automated.parse().map_err(|_| error())?,
    };
    let mut message = lettre::Message::builder()
        .from(from)
        .to(s(value, "to").parse().map_err(|_| error())?)
        .subject(s(value, "subject"));
    if let Some(reply_to) = value["replyTo"].as_str() {
        message = message.reply_to(reply_to.parse().map_err(|_| error())?);
    }
    if let Some(answered) = value["headers"]["In-Reply-To"].as_str() {
        message = message
            .in_reply_to(answered.to_owned())
            .references(answered.to_owned());
    }
    let message = if let Some(html) = value["html"].as_str() {
        message.multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::plain(s(value, "text").to_owned()))
                .singlepart(SinglePart::html(html.to_owned())),
        )
    } else {
        message.body(s(value, "text").to_owned())
    }
    .map_err(|_| error())?;
    client.send(&message).map_err(|e| {
        Error::new(
            if e.is_timeout() {
                "email_timeout"
            } else if e.is_response() {
                "email_smtp_rejected"
            } else {
                "email_smtp_delivery_failed"
            },
            503,
        )
    })?;
    Ok(())
}
