//! A frame: a page of a feature's own that one of its dashboard pages shows in a frame, at the
//! same address, under rules of its own. The dashboard's rules stay as they are, so what one
//! frame is allowed reaches no other page.
use axum::{
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};

/// What a frame's page runs, and what its rules allow it.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The frontend entry it runs, `<feature>.<name>`: the feature's `frontend/frames/<name>/`.
    pub entry: &'static str,
    /// Its page's title, which a screen reader reads for the frame.
    pub title: &'static str,
    /// What it is allowed beyond the dashboard's own rules, each a directive and the sources
    /// added to it, as `("script-src", "'wasm-unsafe-eval'")`. Most frames need nothing.
    pub allows: &'static [(&'static str, &'static str)],
}

/// Marks a response as a frame's page, which the pages at its own address may show in one.
#[derive(Clone, Copy)]
pub(super) struct Framed;

/// The dashboard's own rules, for a page a frame at its own address shows. `allows` adds
/// sources only to those marked.
const RULES: [(&str, &str, bool); 12] = [
    ("default-src", "'self'", false),
    ("script-src", "'self'", true),
    ("style-src", "'self' 'unsafe-inline'", true),
    ("img-src", "'self' data: blob:", true),
    ("media-src", "'self' blob:", true),
    ("connect-src", "'self'", true),
    ("font-src", "'self'", true),
    ("worker-src", "'self'", true),
    ("object-src", "'none'", false),
    ("base-uri", "'none'", false),
    ("frame-ancestors", "'self'", false),
    ("form-action", "'none'", false),
];

/// A frame is at the dashboard's address, so what it runs acts as the member who opened it:
/// it runs the platform's own code alone. All these rules take beyond it.
const OWN_CODE: [(&str, &[&str]); 2] = [
    ("script-src", &["'wasm-unsafe-eval'"]),
    ("worker-src", &["blob:"]),
];

impl Frame {
    /// Panics unless its entry is `<feature>.<name>` and it adds only sources to the rules a
    /// frame may loosen, none of them code from another address, so a mistake stops the
    /// server at startup, not a member at its page.
    pub(super) fn check(&self, path: &str) {
        let named = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        assert!(
            self.entry
                .split_once('.')
                .is_some_and(|(feature, name)| named(feature) && named(name)),
            "{path}: a frame's entry is <feature>.<name>, not {}",
            self.entry
        );
        for (directive, sources) in self.allows {
            assert!(
                RULES
                    .iter()
                    .any(|(name, _, loosens)| name == directive && *loosens),
                "{path}: a frame may not add to {directive}"
            );
            assert!(
                !sources.is_empty() && !sources.contains([';', ',']),
                "{path}: {directive} takes sources alone, not {sources}"
            );
            if let Some((_, own)) = OWN_CODE.iter().find(|(name, _)| name == directive) {
                assert!(
                    sources.split(' ').all(|source| own.contains(&source)),
                    "{path}: a frame runs no code from another address, so {directive} takes \
                     {own:?} alone, not {sources}"
                );
            }
        }
    }

    /// How its address names it: its entry's name without its feature, with `-` for `_`.
    pub fn address(&self) -> String {
        let name = self
            .entry
            .split_once('.')
            .map_or(self.entry, |(_, name)| name);
        name.replace('_', "-")
    }

    /// Its rules: the dashboard's own, with what it is allowed beside them.
    fn policy(&self, development: bool) -> String {
        RULES
            .iter()
            .map(|(directive, sources, _)| {
                let allowed: String = self
                    .allows
                    .iter()
                    .filter(|(name, _)| name == directive)
                    .map(|(_, more)| format!(" {more}"))
                    .collect();
                // The dev server's pages hear of an edit over a socket.
                let dev = if development && *directive == "connect-src" {
                    " ws:"
                } else {
                    ""
                };
                format!("{directive} {sources}{allowed}{dev}")
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Its page, in the dashboard's `dark` theme or its light one, so it never flashes the
    /// other before its styles load.
    pub(super) fn page(&self, dark: bool, development: bool) -> Response {
        let theme = if dark { "dark" } else { "light" };
        let title = self.title.replace('&', "&amp;").replace('<', "&lt;");
        let script = self.entry.replace(['.', '_'], "-");
        let html = format!(
            "<!doctype html>\n<html lang=\"en\" data-theme=\"{theme}\">\n<head>\n\
             <meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <meta name=\"color-scheme\" content=\"{theme}\">\n\
             <title>{title}</title>\n</head>\n<body>\n<div id=\"root\"></div>\n\
             <script type=\"module\" src=\"/assets/frame-{script}.js\"></script>\n\
             </body>\n</html>\n"
        );
        let mut response =
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response();
        if let Ok(policy) = HeaderValue::from_str(&self.policy(development)) {
            response
                .headers_mut()
                .insert(header::CONTENT_SECURITY_POLICY, policy);
        }
        response.extensions_mut().insert(Framed);
        response
    }
}

#[cfg(test)]
#[path = "../../tests/backend/http/frame.rs"]
mod tests;
