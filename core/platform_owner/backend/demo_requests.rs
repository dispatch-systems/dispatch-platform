//! Requests for a demo, as the public site's form sends them: each kept once for the platform
//! owners, who are emailed it, say where they stand with it, and write back and forth with
//! whoever asked. A reply goes out as an email from Dispatch's own address, by the owner's name,
//! on Dispatch's letterhead; the answer to it comes back through the mail Worker, signed, and
//! joins the request's conversation.
use crate::{
    Code, Error, Result,
    accounts::api::types::PublicUser,
    db::{FromRow, Row, Store, iso},
    ensure,
    foundation::{config::Config, crypto, validate as v},
    platform_owner::api::types::{
        DemoConversation, DemoDelivery, DemoLatest, DemoMessage, DemoRequest, DemoStatus,
    },
    server::mail::{Envelope, sender_name, templates},
};
use axum::http::HeaderMap;
use rusqlite::params;
use serde_json::Value;

/// The kind of email a new request's notice is, as the mail log names it.
const NOTICE: &str = "demo_request";
/// The kind an owner's reply to whoever asked is.
pub const REPLY: &str = "demo_reply";
/// The kind the notice of their answer is.
const ANSWERED: &str = "demo_answer";
/// What the first email about a request is called. Later ones answer it.
const SUBJECT: &str = "Your Dispatch demo request";
/// The address replies come from where no setting names one: on the dev server and in tests.
const FIXTURE_ADDRESS: &str = "contact@dispatch.test";
/// The most characters of a message kept: a reply's, and an answer's once what it quotes is cut.
pub const MESSAGE_MOST: usize = 10_000;
/// The most characters of a message the list of requests shows.
const LATEST_MOST: usize = 140;
/// The most answers kept in an hour, whoever sends them: anyone may write to a reply address.
const ANSWERS_HOURLY: i64 = 240;
/// What signs a request where no site sends any: on the dev server and in tests.
pub const FIXTURE_SECRET: &str = "fixture-demo-requests-secret-0123456789";
/// The fewest characters a secret may have. A shorter one is taken as none.
const SECRET_LEAST: usize = 32;
/// The most requests kept in an hour, whoever sends them: the site limits each visitor, and this
/// bounds what a flood there, or a secret that got out, can store and email.
const HOURLY: i64 = 120;
const HOUR_MS: i64 = 60 * 60 * 1000;

/// The secret the site signs each request with, `DEMO_REQUESTS_SECRET` under the environment's
/// prefix: none takes no requests, so the route answers as if it weren't there.
pub fn secret(config: &Config) -> Option<String> {
    config
        .setting("DEMO_REQUESTS_SECRET")
        .filter(|secret| secret.len() >= SECRET_LEAST)
        .or_else(|| config.fixture.then(|| FIXTURE_SECRET.to_owned()))
}

/// The address an owner's replies are sent from, `DEMO_REPLIES_ADDRESS` under the environment's
/// prefix, while email is on. With none, the owner writes from their own mail app.
pub fn replies_from(config: &Config) -> Option<String> {
    let address = |value: &String| {
        value.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && !local.contains('+') && domain.contains('.')
        })
    };
    config
        .setting("DEMO_REPLIES_ADDRESS")
        .filter(address)
        .or_else(|| config.fixture.then(|| FIXTURE_ADDRESS.to_owned()))
        .filter(|_| config.mail_available())
}
/// Where an answer to a request's emails goes: the address they come from, with the request's
/// own token after a `+`, which the mail service delivers as it does the address without.
fn reply_address(from: &str, token: &str) -> String {
    let (local, domain) = from.split_once('@').unwrap_or((from, ""));
    format!("{local}+{token}@{domain}")
}
/// The secret the mail Worker signs each answer with, `DEMO_REPLIES_SECRET` under the
/// environment's prefix, its `REPLIES_SECRET`: answers' own, apart from the token the platform
/// sends mail through it with. None takes no answers.
pub fn answers_secret(config: &Config) -> Option<String> {
    config
        .setting("DEMO_REPLIES_SECRET")
        .filter(|secret| secret.len() >= SECRET_LEAST)
        .or_else(|| config.fixture.then(|| FIXTURE_SECRET.to_owned()))
}

/// Whether `body` came from the site: signed with `secret` as `v1:<timestamp>:<body>`, at a
/// time within five minutes of `now`, in seconds, so one sent again later is refused.
pub fn signed(secret: &str, headers: &HeaderMap, body: &str, now: i64) -> bool {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    };
    let timestamp = header("x-dispatch-timestamp");
    let Some(sent) = header("x-dispatch-signature").strip_prefix("v1=") else {
        return false;
    };
    if timestamp
        .parse::<i64>()
        .map_or(true, |at| (now - at).abs() > 5 * 60)
    {
        return false;
    }
    let made = crypto::hmac(secret.as_bytes(), &format!("v1:{timestamp}:{body}"));
    crypto::equal(&crypto::hex(&made), sent)
}

/// What a visitor asked with, as the site sent it.
pub struct Asked {
    submission: String,
    name: String,
    email: String,
    dsp: String,
    message: String,
}
impl Asked {
    /// A request's fields, each within what the form allows: a name and a DSP's name on one
    /// line, an address an email reaches, and a message that may be empty.
    pub fn of(sent: &Value) -> Result<Self> {
        v::fields(sent, &["id", "name", "email", "dsp", "message"])?;
        let line = |key: &str| {
            let text = v::name(sent, key, 100)?;
            ensure(!text.chars().any(char::is_control), "invalid_input", 400)?;
            Ok::<_, Error>(text)
        };
        let submission = v::text(sent, "id", 16, 64)?;
        ensure(v::token(submission, 64), "invalid_input", 400)?;
        Ok(Self {
            submission: submission.to_owned(),
            name: line("name")?,
            email: v::email(sent, "email")?,
            dsp: line("dsp")?,
            message: v::text(sent, "message", 0, 2000)?.trim().to_owned(),
        })
    }
}

/// An answer to a request's emails, as the mail Worker sent it.
pub struct Answer {
    token: String,
    from: String,
    text: String,
    key: String,
    message_id: Option<String>,
    attachments: i64,
}
impl Answer {
    /// An answer's fields: the token of the address it was written to, the address it came
    /// from, its text, what its email is known by, that email's own ID where it has one, and
    /// how many files came with it. One that came with a file may say nothing.
    pub fn of(sent: &Value) -> Result<Self> {
        v::fields(
            sent,
            &["token", "from", "text", "key", "messageId", "attachments"],
        )?;
        let token = v::text(sent, "token", 1, 64)?;
        ensure(v::token(token, 64), "invalid_input", 400)?;
        let text = v::text(sent, "text", 0, 100_000)?;
        let attachments = v::integer(sent, "attachments", 0, 99)?;
        ensure(
            !text.trim().is_empty() || attachments > 0,
            "invalid_input",
            400,
        )?;
        let message_id = match &sent["messageId"] {
            Value::Null => None,
            _ => Some(v::text(sent, "messageId", 1, 998)?.to_owned()),
        };
        Ok(Self {
            token: token.to_owned(),
            from: v::email(sent, "from")?,
            text: text.to_owned(),
            key: v::text(sent, "key", 1, 998)?.to_owned(),
            message_id,
            attachments,
        })
    }
}

/// What an owner signs a reply with, and is named by where it comes from: their first name and
/// the first letter of their last, as "Morgan R". An account with no last name gives the first
/// alone, and one with no first name, nothing.
fn short_name(owner: &PublicUser) -> String {
    let first = owner.first_name.trim();
    match owner.last_name.trim().chars().next() {
        Some(initial) if !first.is_empty() => format!("{first} {}", initial.to_uppercase()),
        _ => first.to_owned(),
    }
}

/// What they wrote, without the email it answers quoted beneath: the text up to the first line
/// a mail app starts a quotation with, or all of it where that leaves nothing.
fn written(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let says_who_wrote = |line: &str| line.ends_with("wrote:");
    let quotes = |at: usize| {
        let line = lines[at].trim_start();
        line.starts_with('>')
            || line == "-----Original Message-----"
            || line.starts_with("________________________________")
            // "On <a date>, <someone> wrote:", which a long address breaks over two lines.
            || (line.starts_with("On ")
                && (says_who_wrote(line) || lines.get(at + 1).is_some_and(|next| says_who_wrote(next))))
    };
    let end = (0..lines.len())
        .find(|&at| quotes(at))
        .unwrap_or(lines.len());
    let own = lines[..end].join("\n");
    let kept = if own.trim().is_empty() { &text } else { &own };
    kept.trim().chars().take(MESSAGE_MOST).collect()
}

impl FromRow for DemoRequest {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let latest: Option<String> = row.get("latest")?;
        let direction: Option<String> = row.get("latest_direction")?;
        let mine = direction.as_deref() == Some("out");
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            email: row.get("email")?,
            dsp: row.get("dsp_name")?,
            message: row.get("message")?,
            status: row.get("status")?,
            received_at: row.get("received_at")?,
            heard_at: row.get("heard_at")?,
            unread: row.get("unread")?,
            latest: latest.map(|text| DemoLatest {
                // On one line, as a row of the list shows it.
                text: text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(LATEST_MOST)
                    .collect(),
                mine,
            }),
        })
    }
}
impl FromRow for DemoMessage {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let direction: String = row.get("direction")?;
        Ok(Self {
            id: row.get("id")?,
            mine: direction == "out",
            author: row.get("author")?,
            body: row.get("body")?,
            attachments: row.get("attachments")?,
            delivery: row.get("state")?,
            written_at: row.get("written_at")?,
        })
    }
}

impl Store {
    /// Keeps what a visitor asked and emails the platform owners, the first time the site
    /// sends it: one it sends again, as after an answer it never got, changes nothing, even
    /// once the owner has deleted it.
    pub fn keep_demo_request(&self, asked: &Asked) -> Result<()> {
        let known = self.platform.one(
            "SELECT 1 FROM demo_requests WHERE submission=?",
            [&asked.submission],
        )?;
        if known.is_some() {
            return Ok(());
        }
        self.throttle("demo-requests:all", HOURLY, HOUR_MS)?;
        let id = crypto::id("dmr")?;
        self.platform.exec(
            "INSERT INTO demo_requests(id,submission,name,email,dsp_name,message,received_at) \
             VALUES (?,?,?,?,?,?,?)",
            params![
                id,
                asked.submission,
                asked.name,
                asked.email,
                asked.dsp,
                asked.message,
                iso()
            ],
        )?;
        let notices = self.notify_demo_request(asked);
        self.file_demo_notices(&id, &notices)
    }
    /// Files the notices the outbox holds about a request under it, so that deleting the request
    /// takes with it any still to be sent.
    fn file_demo_notices(&self, request: &str, notices: &[String]) -> Result<()> {
        for mail in notices {
            self.platform.exec(
                "INSERT INTO demo_notices(mail_id,request_id) VALUES (?,?)",
                params![mail, request],
            )?;
        }
        Ok(())
    }
    /// Emails the owners a request, and gives the outbox's ID for each notice.
    fn notify_demo_request(&self, asked: &Asked) -> Vec<String> {
        let config = &self.config;
        let subject = format!("{} asked for a demo", asked.dsp);
        let from = format!("{} at {}, {}", asked.name, asked.dsp, asked.email);
        let url = format!("{}/#new-clients", config.origin);
        self.notify_platform_owners(NOTICE, |_| {
            let mut paragraphs = vec![from.as_str()];
            if !asked.message.is_empty() {
                paragraphs.push(&asked.message);
            }
            templates::notice(&templates::Notice {
                origin: &config.origin,
                dev: config.environment.is_preview(),
                subject: &subject,
                preheader: &from,
                heading: "New demo request",
                paragraphs: &paragraphs,
                action: Some(("Open New Clients", &url)),
                note: "",
                footer: "You're getting this because you're a platform owner of Dispatch.",
            })
        })
    }
    /// Every request the owner hasn't deleted, each with the start of the last message of its
    /// conversation, the one they wrote in last first: a request as it comes, and again when
    /// they answer.
    pub fn demo_requests(&self) -> Result<Vec<DemoRequest>> {
        self.platform.query_as(
            "SELECT r.id,r.name,r.email,r.dsp_name,r.message,r.status,r.received_at,r.unread,\
             m.body latest,m.direction latest_direction,COALESCE((SELECT max(written_at) \
             FROM demo_messages WHERE request_id=r.id AND direction='in'),r.received_at) heard_at \
             FROM demo_requests r \
             LEFT JOIN demo_messages m ON m.rowid=(SELECT rowid FROM demo_messages \
             WHERE request_id=r.id ORDER BY written_at DESC,rowid DESC LIMIT 1) \
             WHERE r.deleted_at IS NULL ORDER BY heard_at DESC,r.id DESC",
            [],
        )
    }
    /// How many requests wait on the owner: those nobody has answered yet, and those whose
    /// answer the owner hasn't read.
    pub fn new_demo_requests(&self) -> Result<i64> {
        let new: Option<(i64,)> = self.platform.one_as(
            "SELECT count(*) FROM demo_requests WHERE (status=? OR unread=1) AND deleted_at IS NULL",
            [DemoStatus::New],
        )?;
        Ok(new.map_or(0, |(count,)| count))
    }
    /// What was written about a request since it came, the oldest first, for the owner `reader`,
    /// and whether they can reply from the page.
    pub fn demo_conversation(&self, reader: &PublicUser, id: &str) -> Result<DemoConversation> {
        self.demo_request_dsp(id)?;
        Ok(DemoConversation {
            replies: replies_from(&self.config).is_some(),
            you: reader.name(),
            // How sending a reply went is as the outbox has it while it holds the reply, so one
            // an owner tries again from the mail log is being sent once more. Once it holds it
            // no longer, a reply that was sent stays sent, and one still to be sent won't be:
            // it waited there too long, or an owner dropped it.
            messages: self.platform.query_as(
                "SELECT m.id,m.direction,m.author,m.body,m.attachments,m.written_at,\
                 CASE WHEN o.status='pending' THEN 'sending' \
                 WHEN o.status IN ('sent','failed') THEN o.status \
                 WHEN m.state='sending' THEN 'failed' ELSE m.state END state \
                 FROM demo_messages m LEFT JOIN outbox o ON o.id=m.mail_id \
                 WHERE m.request_id=? ORDER BY m.written_at,m.rowid",
                [id],
            )?,
        })
    }
    /// Emails whoever asked what the owner `actor` wrote, keeps it in the request's conversation
    /// and notes it in the audit log. An answer to it goes to an address of the request's own
    /// (`reply_address`). The first reply to a new request says it has been contacted, and a
    /// reply reads whatever they had answered.
    pub fn reply_to_demo_request(&self, actor: &PublicUser, id: &str, text: &str) -> Result<()> {
        let from = replies_from(&self.config)
            .ok_or_else(|| Error::new("demo_replies_unavailable", 409))?;
        let writer = short_name(actor);
        let name = if writer.is_empty() {
            templates::SITE_NAME.to_owned()
        } else {
            format!("{writer} at {}", templates::SITE_NAME)
        };
        // One the mail Worker wouldn't send it from, as a name with a line break in it, it comes
        // from the product alone.
        let name = if sender_name(&name) {
            name
        } else {
            templates::SITE_NAME.to_owned()
        };
        self.platform.transaction(|| {
            let request: Option<(String, String, DemoStatus, Option<String>)> =
                self.platform.one_as(
                    "SELECT email,dsp_name,status,reply_token FROM demo_requests \
                     WHERE id=? AND deleted_at IS NULL",
                    [id],
                )?;
            let (to, dsp, status, token) =
                request.ok_or_else(|| Error::new("demo_request_not_found", 404))?;
            let token = match token {
                Some(token) => token,
                None => crypto::hex(&crypto::random::<10>()?),
            };
            // Their last answer, which this one answers; with none, a first email or one more
            // after it.
            let answered: Option<(Option<String>,)> = self.platform.one_as(
                "SELECT message_id FROM demo_messages WHERE request_id=? AND direction='in' \
                 ORDER BY written_at DESC,rowid DESC LIMIT 1",
                [id],
            )?;
            let begun = self
                .platform
                .one("SELECT 1 FROM demo_messages WHERE request_id=?", [id])?
                .is_some();
            let subject = if begun {
                format!("Re: {SUBJECT}")
            } else {
                SUBJECT.to_owned()
            };
            let envelope = Envelope {
                name: &name,
                from: &from,
                reply_to: &reply_address(&from, &token),
                answering: answered.as_ref().and_then(|(id,)| id.as_deref()),
            };
            let letter = templates::letter(&templates::Letter {
                origin: &self.config.origin,
                subject: &subject,
                text,
            });
            // Its text, its letterhead and what goes with them fit in what the Worker reads.
            let mail = self
                .email_outside(REPLY, &envelope, &to, &letter)
                .map_err(|error| {
                    if error.is(Code::EmailTooLarge) {
                        Error::new("demo_reply_too_long", 400)
                    } else {
                        error
                    }
                })?;
            self.platform.exec(
                "INSERT INTO demo_messages(id,request_id,direction,author,body,mail_id,state,\
                 written_at) VALUES (?,?,'out',?,?,?,?,?)",
                params![
                    crypto::id("dmm")?,
                    id,
                    actor.name(),
                    text,
                    mail,
                    DemoDelivery::Sending,
                    iso()
                ],
            )?;
            let status = if status == DemoStatus::New {
                DemoStatus::Contacted
            } else {
                status
            };
            self.platform.exec(
                "UPDATE demo_requests SET reply_token=?,status=?,unread=0 WHERE id=?",
                params![token, status, id],
            )?;
            self.audit_with(
                Some(&actor.id),
                None,
                "demo_request.replied",
                "",
                Some(&dsp),
                &[],
            )
        })
    }
    /// Says how sending the reply the outbox holds as `mail` went, for its conversation. Mail of
    /// any other kind is no reply, and changes nothing.
    pub fn demo_reply_delivered(&self, mail: &str, sent: bool) -> Result<()> {
        let state = if sent {
            DemoDelivery::Sent
        } else {
            DemoDelivery::Failed
        };
        self.platform.exec(
            "UPDATE demo_messages SET state=? WHERE mail_id=?",
            params![state, mail],
        )?;
        Ok(())
    }
    /// Keeps an answer to a request's emails in its conversation, unread, and emails the
    /// platform owners, the first time the mail Worker sends it. The request is the one whose
    /// reply address it was written to; with none, there is nothing to keep it under.
    pub fn keep_demo_answer(&self, answer: &Answer) -> Result<()> {
        let request: Option<(String, String)> = self.platform.one_as(
            "SELECT id,dsp_name FROM demo_requests WHERE reply_token=? AND deleted_at IS NULL",
            [&answer.token],
        )?;
        let (id, dsp) = request.ok_or_else(|| Error::new("demo_request_not_found", 404))?;
        let known = self.platform.one(
            "SELECT 1 FROM demo_messages WHERE request_id=? AND email_key=?",
            params![id, answer.key],
        )?;
        if known.is_some() {
            return Ok(());
        }
        self.throttle("demo-replies:all", ANSWERS_HOURLY, HOUR_MS)?;
        let body = written(&answer.text);
        self.platform.transaction(|| {
            self.platform.exec(
                "INSERT INTO demo_messages(id,request_id,direction,author,body,attachments,\
                 email_key,message_id,written_at) VALUES (?,?,'in',?,?,?,?,?,?)",
                params![
                    crypto::id("dmm")?,
                    id,
                    answer.from,
                    body,
                    answer.attachments,
                    answer.key,
                    answer.message_id,
                    iso()
                ],
            )?;
            self.platform
                .exec("UPDATE demo_requests SET unread=1 WHERE id=?", [&id])?;
            Ok(())
        })?;
        let notices = self.notify_demo_answer(&id, &dsp, &answer.from, &body);
        self.file_demo_notices(&id, &notices)
    }
    /// Emails the owners an answer, and gives the outbox's ID for each notice.
    fn notify_demo_answer(&self, id: &str, dsp: &str, from: &str, body: &str) -> Vec<String> {
        let config = &self.config;
        let subject = format!("{dsp} answered");
        let url = format!("{}/#new-clients?request={id}", config.origin);
        // One that came with a file may say nothing.
        let said = [from, body];
        let said = if body.is_empty() {
            &said[..1]
        } else {
            &said[..]
        };
        self.notify_platform_owners(ANSWERED, |_| {
            templates::notice(&templates::Notice {
                origin: &config.origin,
                dev: config.environment.is_preview(),
                subject: &subject,
                preheader: from,
                heading: "New answer",
                paragraphs: said,
                action: Some(("Open the conversation", &url)),
                note: "",
                footer: "You're getting this because you're a platform owner of Dispatch.",
            })
        })
    }
    /// Says the owner has read a request's conversation as far as `through`, the last answer
    /// the page showed them. An answer that has come since stays unread.
    pub fn read_demo_request(&self, id: &str, through: &str) -> Result<()> {
        self.demo_request_dsp(id)?;
        self.platform.exec(
            "UPDATE demo_requests SET unread=0 WHERE id=?1 AND ?2=(SELECT id FROM demo_messages \
             WHERE request_id=?1 AND direction='in' ORDER BY written_at DESC,rowid DESC LIMIT 1)",
            params![id, through],
        )?;
        Ok(())
    }
    /// Says where the owner `actor` stands with a request, and notes it in the audit log by the
    /// DSP that asked.
    pub fn set_demo_request_status(&self, actor: &str, id: &str, status: DemoStatus) -> Result<()> {
        self.platform.transaction(|| {
            let dsp = self.demo_request_dsp(id)?;
            self.platform.exec(
                "UPDATE demo_requests SET status=? WHERE id=?",
                params![status, id],
            )?;
            self.audit_with(
                Some(actor),
                None,
                "demo_request.status_changed",
                status.as_str(),
                Some(&dsp),
                &[],
            )
        })
    }
    /// Deletes a request for the owner `actor`, and notes it in the audit log by the DSP that
    /// asked. Everything it held goes; its row stays, empty, under the site's ID for it, so the
    /// site sending that one again doesn't bring it back, and an answer to its emails finds no
    /// request. Marked deleted, the database itself takes its conversation and every email
    /// about it with it, sent or still to be (the trigger `demo_requests_deleted`).
    pub fn delete_demo_request(&self, actor: &str, id: &str) -> Result<()> {
        self.platform.transaction(|| {
            let dsp = self.demo_request_dsp(id)?;
            self.platform.exec(
                "UPDATE demo_requests SET name='',email='',dsp_name='',message='',deleted_at=? \
                 WHERE id=?",
                params![iso(), id],
            )?;
            self.audit_with(
                Some(actor),
                None,
                "demo_request.deleted",
                "",
                Some(&dsp),
                &[],
            )
        })
    }
    /// The name of the DSP a request the owner still has came from, as an audit entry names
    /// the request.
    fn demo_request_dsp(&self, id: &str) -> Result<String> {
        let dsp: Option<(String,)> = self.platform.one_as(
            "SELECT dsp_name FROM demo_requests WHERE id=? AND deleted_at IS NULL",
            [id],
        )?;
        dsp.map(|(dsp,)| dsp)
            .ok_or_else(|| Error::new("demo_request_not_found", 404))
    }
}
