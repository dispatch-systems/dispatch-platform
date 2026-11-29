// Transactional email bodies. Mail clients ignore stylesheets and SVG, so the
// layout is nested tables with inline styles and the mark is a hosted PNG. The pieces they are
// built of are public, for the emails other owners write in the same layout.

pub const FONT: &str =
    "Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";
pub const INK: &str = "#171b25";
pub const MUTED: &str = "#626b7a";
pub const BORDER: &str = "#e3e7ee";
const PRIMARY: &str = "#2055ed";
const PAGE: &str = "#f4f6fa";
// Every email comes from a no-reply address; each one says so where a reader looks first
// when they want to answer.
pub const NO_REPLY: &str = "This is an automated email. Replies to it are not read.";
// Matches the dashboard DspAvatar tones as (ink, surface).
const TONES: [(&str, &str); 5] = [
    ("#51647d", "#eaf0f7"),
    ("#36765e", "#eaf4ee"),
    ("#6553aa", "#f0edf9"),
    ("#51647d", "#eaf0f7"),
    ("#427380", "#e9f3f5"),
];

pub struct Message {
    pub subject: String,
    pub text: String,
    pub html: String,
}

pub struct Invitation<'a> {
    pub origin: &'a str,
    pub dev: bool,
    pub to: &'a str,
    pub inviter: &'a str,
    pub dsp: &'a str,
    pub role: &'a str,
    pub url: &'a str,
    pub expires_at: i64,
    pub onboarding: bool,
}

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn strong(value: &str) -> String {
    format!(
        r#"<strong style="color:{INK};font-weight:600">{}</strong>"#,
        escape(value)
    )
}

// Same initials and tone selection as the dashboard DspAvatar.
fn avatar(name: &str) -> String {
    let upper = name.to_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let initials: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    let hash = words
        .join(" ")
        .chars()
        .fold(0u32, |hash, c| hash.wrapping_mul(31).wrapping_add(c as u32));
    let (ink, surface) = TONES[(hash % 5) as usize];
    format!(
        r#"<table role="presentation" cellpadding="0" cellspacing="0" style="margin-bottom:22px"><tr><td width="48" height="48" align="center" style="width:48px;height:48px;border-radius:10px;background:{surface};color:{ink};font:600 15px {FONT};letter-spacing:-.2px">{}</td></tr></table>"#,
        escape(&initials)
    )
}

pub fn heading(value: &str) -> String {
    format!(
        r#"<h1 style="margin:0 0 10px;font:600 22px/1.3 {FONT};letter-spacing:-.4px;color:{INK}">{}</h1>"#,
        escape(value)
    )
}

pub fn action(label: &str, url: &str, note: &str) -> String {
    let url = escape(url);
    format!(
        r#"<table role="presentation" cellpadding="0" cellspacing="0"><tr><td style="border-radius:8px;background:{PRIMARY}"><a href="{url}" style="display:inline-block;padding:13px 24px;font:600 15px {FONT};color:#ffffff;text-decoration:none">{label}</a></td></tr></table><p style="margin:18px 0 0;font:400 13px/1.6 {FONT};color:{MUTED}">{note}</p><p style="margin:28px 0 0;padding-top:20px;border-top:1px solid {BORDER};font:400 12px/1.6 {FONT};color:{MUTED}">Button not working? Paste this link into your browser:<br><a href="{url}" style="color:{PRIMARY};text-decoration:none;word-break:break-all">{url}</a></p>"#
    )
}

pub fn shell(origin: &str, dev: bool, preheader: &str, body: &str, footer: &str) -> String {
    let pill = if dev {
        format!(
            r#" <span style="display:inline-block;vertical-align:middle;margin-left:8px;padding:2px 7px;border-radius:999px;background:#fdf0d5;color:#8a5a00;font:600 10px {FONT};letter-spacing:.6px">DEV</span>"#
        )
    } else {
        String::new()
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta name="color-scheme" content="light dark"><meta name="supported-color-schemes" content="light dark"></head><body style="margin:0;padding:0;background:{PAGE}"><div style="display:none;max-height:0;overflow:hidden;opacity:0">{}</div><table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:{PAGE}"><tr><td align="center" style="padding:40px 16px"><table role="presentation" width="520" cellpadding="0" cellspacing="0" style="width:100%;max-width:520px"><tr><td style="padding:0 4px 20px"><img src="{}/assets/email-mark.png" width="24" height="24" alt="" style="vertical-align:middle;border:0"><span style="vertical-align:middle;margin-left:9px;font:600 19px {FONT};letter-spacing:-.6px;color:{INK}">Dispatch</span>{pill}</td></tr><tr><td style="background:#ffffff;border:1px solid {BORDER};border-radius:12px;padding:36px 36px 32px">{body}</td></tr><tr><td style="padding:20px 4px 0;font:400 12px/1.6 {FONT};color:{MUTED}">{}</td></tr></table></td></tr></table></body></html>"#,
        escape(preheader),
        escape(origin),
        escape(footer)
    )
}

pub fn invitation(i: &Invitation) -> Message {
    // Roles are named by each DSP, so the article follows the name's first letter.
    let article = if i
        .role
        .starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u'])
    {
        "an"
    } else {
        "a"
    };
    let expires = jiff::Timestamp::from_millisecond(i.expires_at)
        .map(|at| at.strftime("%B %-d, %Y").to_string())
        .unwrap_or_default();
    // A DSP awaiting onboarding still has its placeholder name, so that copy never shows it.
    let (subject, label) = if i.onboarding {
        (
            "Set up your DSP on Dispatch".to_owned(),
            "Start DSP onboarding",
        )
    } else {
        (format!("Join {} on Dispatch", i.dsp), "Accept invitation")
    };
    let lead = |mark: &dyn Fn(&str) -> String| {
        let who = if i.inviter.is_empty() {
            "You've been invited".to_owned()
        } else {
            format!("{} invited you", mark(i.inviter))
        };
        if i.onboarding {
            format!(
                "{who} to set up a new DSP on Dispatch as its {}. Create your account, then finish configuring your DSP.",
                mark("owner")
            )
        } else {
            format!(
                "{who} to join {} as {article} {}.",
                mark(i.dsp),
                mark(i.role)
            )
        }
    };
    let (lead, lead_html) = (lead(&str::to_owned), lead(&strong));
    let note = format!("This invitation expires on {expires}.");
    let footer = format!(
        "This invitation was sent to {}. If you weren't expecting it, you can safely ignore this email. {NO_REPLY}",
        i.to
    );
    let body = format!(
        r#"{}{}<p style="margin:0 0 26px;font:400 15px/1.6 {FONT};color:{MUTED}">{lead_html}</p>{}"#,
        if i.onboarding {
            String::new()
        } else {
            avatar(i.dsp)
        },
        heading(&subject),
        action(label, i.url, &note)
    );
    Message {
        text: format!(
            "{subject}\n\n{lead}\n\n{label}: {}\n\n{note}\n\n{footer}",
            i.url
        ),
        html: shell(i.origin, i.dev, &lead, &body, &footer),
        subject,
    }
}

pub fn reset(origin: &str, dev: bool, to: &str, url: &str) -> Message {
    let note = "This link expires in 30 minutes and can only be used once.";
    let footer = format!(
        "If you didn't request a password reset, you can safely ignore this email. Your password won't change. {NO_REPLY}"
    );
    let body = format!(
        r#"{}<p style="margin:0 0 26px;font:400 15px/1.6 {FONT};color:{MUTED}">We received a request to reset the password for {}.</p>{}"#,
        heading("Reset your password"),
        strong(to),
        action("Reset password", url, note)
    );
    Message {
        subject: "Reset your Dispatch password".into(),
        text: format!(
            "Reset your password\n\nWe received a request to reset the password for {to}.\n\nReset password: {url}\n\n{note}\n\n{footer}"
        ),
        html: shell(
            origin,
            dev,
            "Reset your Dispatch password. This link expires in 30 minutes.",
            &body,
            &footer,
        ),
    }
}

/// An email a feature writes, in Dispatch's own layout: a heading, its paragraphs, a button
/// where the reader goes next, and a footer. Everything it holds is plain text, escaped here.
pub struct Notice<'a> {
    pub origin: &'a str,
    pub dev: bool,
    pub subject: &'a str,
    /// What the inbox shows beside the subject.
    pub preheader: &'a str,
    pub heading: &'a str,
    pub paragraphs: &'a [&'a str],
    /// The button: its label and where it goes.
    pub action: Option<(&'a str, &'a str)>,
    /// A line below the button.
    pub note: &'a str,
    pub footer: &'a str,
}
pub fn notice(n: &Notice) -> Message {
    let paragraph = |text: &str| {
        format!(
            r#"<p style="margin:0 0 18px;font:400 15px/1.6 {FONT};color:{MUTED}">{}</p>"#,
            escape(text)
        )
    };
    let paragraphs: String = n.paragraphs.iter().map(|text| paragraph(text)).collect();
    let body = format!(
        "{}{paragraphs}{}",
        heading(n.heading),
        n.action
            .map(|(label, url)| action(&escape(label), url, &escape(n.note)))
            .unwrap_or_default()
    );
    let footer = format!("{} {NO_REPLY}", n.footer).trim().to_owned();
    let mut text = format!("{}\n\n{}", n.heading, n.paragraphs.join("\n\n"));
    if let Some((label, url)) = n.action {
        text += &format!("\n\n{label}: {url}");
    }
    if !n.note.is_empty() {
        text += &format!("\n\n{}", n.note);
    }
    text += &format!("\n\n{footer}");
    Message {
        subject: n.subject.to_owned(),
        text,
        html: shell(n.origin, n.dev, n.preheader, &body, &footer),
    }
}

/// The public site, which an owner's own email links to beneath their name. The platform has no
/// setting for it: it is the same site whichever environment sends the email.
pub const SITE: &str = "https://dspdispatch.com";
/// The product's name as its site goes by it, which an owner's own email comes from.
pub const SITE_NAME: &str = "DSPDispatch";

/// An email an owner writes someone outside, on Dispatch's letterhead: their text as they wrote
/// it, signed, then Dispatch's mark, its name and its site. No frame and no heading, so it reads
/// as a person's email.
pub struct Letter<'a> {
    pub origin: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    /// The name it is signed with, or none.
    pub signature: &'a str,
}
pub fn letter(l: &Letter) -> Message {
    let text = l.text.replace("\r\n", "\n");
    // Each line as written, blank ones too.
    let written: Vec<String> = text.split('\n').map(escape).collect();
    let line = format!("font:400 15px/1.6 {FONT};color:{INK}");
    let signature = if l.signature.is_empty() {
        String::new()
    } else {
        format!(
            r#"<p style="margin:20px 0 0;{line}">{}</p>"#,
            escape(l.signature)
        )
    };
    let site = SITE.trim_start_matches("https://");
    let html = format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta name="color-scheme" content="light dark"><meta name="supported-color-schemes" content="light dark"></head><body style="margin:0;padding:0;background:#ffffff"><table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#ffffff"><tr><td align="left" style="padding:24px 16px"><table role="presentation" width="600" cellpadding="0" cellspacing="0" style="width:100%;max-width:600px"><tr><td align="left"><p style="margin:0;{line}">{}</p>{signature}<p style="margin:28px 0 0;padding-top:16px;border-top:1px solid {BORDER};font:400 13px/1.6 {FONT};color:{MUTED}"><img src="{}/assets/email-mark.png" width="16" height="16" alt="" style="vertical-align:middle;border:0"><span style="vertical-align:middle;margin-left:7px;font-weight:600;color:{INK}">{SITE_NAME}</span><span style="vertical-align:middle"> · <a href="{SITE}" style="color:{MUTED};text-decoration:underline">{site}</a></span></p></td></tr></table></td></tr></table></body></html>"#,
        written.join("<br>"),
        escape(l.origin),
    );
    let mut plain = text.clone();
    if !l.signature.is_empty() {
        plain += &format!("\n\n{}", l.signature);
    }
    plain += &format!("\n\n{SITE_NAME} · {site}");
    Message {
        subject: l.subject.to_owned(),
        text: plain,
        html,
    }
}

#[cfg(test)]
#[path = "../../tests/backend/mail/templates.rs"]
mod tests;
