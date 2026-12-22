//! Which accounts a browser has signed in to, kept in the browser itself: a cookie holding the
//! browser's own random name and, for each account signed in to from it, a mark only this
//! server can make for that account and that browser. A sign-in without its account's mark is
//! from a new browser, and the account's owner is told (`notices`). The server keeps nothing
//! but when each account started being told, so nobody hears of a browser they used before.
use crate::{Result, foundation::crypto};

/// How many accounts a browser is remembered for, the latest first: a dispatch office's
/// shared computer signs in as several people.
const MOST_ACCOUNTS: usize = 8;
/// The length of a browser's name and of each mark: 128 bits, base64.
const LENGTH: usize = 22;

/// What a browser's cookie says once an account signs in from it: whether it had signed in to
/// that account before, and the cookie it keeps from now on.
pub(super) struct Recognized {
    pub known: bool,
    pub cookie: String,
}

/// Reads `cookie`, the browser's own, for `user` of `scope`'s directory (the platform's when
/// none), and adds the account's mark to it, first.
pub(super) fn recognize(
    key: &[u8],
    scope: Option<&str>,
    user: &str,
    cookie: &str,
) -> Result<Recognized> {
    let mut parts = cookie.split('.');
    let name = match parts.next().filter(|name| well_formed(name)) {
        Some(name) => name.to_owned(),
        // A token is 43 characters of the same alphabet; its start is as random.
        None => crypto::token()?[..LENGTH].to_owned(),
    };
    let mark = mark(key, scope, user, &name);
    let marks: Vec<&str> = parts.filter(|each| well_formed(each)).collect();
    let known = marks.iter().any(|each| crypto::equal(each, &mark));
    let kept = std::iter::once(mark.as_str())
        .chain(marks.into_iter().filter(|each| !crypto::equal(each, &mark)))
        .take(MOST_ACCOUNTS);
    let cookie = std::iter::once(name.as_str())
        .chain(kept)
        .collect::<Vec<_>>()
        .join(".");
    Ok(Recognized { known, cookie })
}

fn mark(key: &[u8], scope: Option<&str>, user: &str, name: &str) -> String {
    let scope = scope.unwrap_or("platform");
    crypto::sign(key, &format!("known-browser:{scope}:{user}:{name}"))[..LENGTH].to_owned()
}

fn well_formed(value: &str) -> bool {
    value.len() == LENGTH
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
#[path = "../tests/backend/known_browsers.rs"]
mod tests;
