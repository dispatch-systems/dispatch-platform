//! The page_sources slot: the outside addresses a feature's pages show images from, call or show
//! in a frame, which the dashboard's Content-Security-Policy allows beside its own. Only an outside
//! service whose terms have its media loaded straight from it, in the browser, or whose own page a
//! page of the dashboard's shows, needs one.
use crate::{
    Result,
    foundation::config::Config,
    manifest::{Feature, Registry},
};
use std::collections::BTreeMap;

/// One outside address a feature's pages load from, as its manifest declares it.
pub struct PageSource {
    /// Permanent once shipped: `<feature>.<what>`.
    pub id: &'static str,
    /// What the pages load from it.
    pub loads: Loads,
    pub origin: Origin,
}
/// Where an outside address is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    /// The same on every server: `https://` and a host, nothing more.
    Fixed(&'static str),
    /// Each server's own, in this one of the feature's `env`: as a fixed one, or off Production
    /// `http://localhost:<port>`. A server that doesn't set it has none.
    Setting(&'static str),
}
/// What a page loads from an outside address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Loads {
    /// Images it shows (`img-src`).
    Images,
    /// Calls it makes (`connect-src`).
    Calls,
    /// Pages it shows in a frame (`frame-src`).
    Frames,
}
/// One outside address: `page_source("x.media", Loads::Images, "https://media.example.com")`.
pub const fn page_source(id: &'static str, loads: Loads, origin: &'static str) -> PageSource {
    PageSource {
        id,
        loads,
        origin: Origin::Fixed(origin),
    }
}
/// One each server names in its environment:
/// `page_source_set_by("x.pages", Loads::Frames, "X_ORIGIN")`.
pub const fn page_source_set_by(
    id: &'static str,
    loads: Loads,
    setting: &'static str,
) -> PageSource {
    PageSource {
        id,
        loads,
        origin: Origin::Setting(setting),
    }
}
impl PageSource {
    /// Its address on this server: none where its setting is unset.
    pub fn at(&self, config: &Config) -> Option<String> {
        match self.origin {
            Origin::Fixed(origin) => Some(origin.to_owned()),
            Origin::Setting(name) => config.setting(name),
        }
    }
}

impl Registry {
    /// Every feature's page_sources, each with its feature, in the registry's order.
    pub fn page_sources(&self) -> impl Iterator<Item = (&'static Feature, &'static PageSource)> {
        self.features.iter().flat_map(|feature| {
            feature
                .page_sources
                .iter()
                .map(move |each| (*feature, each))
        })
    }
    /// The addresses this server's settings name, by their page_source's id, for the dashboard to
    /// know before anyone signs in: every DSP's features' alone, never a custom one's.
    pub fn page_sources_set(&self, config: &Config) -> BTreeMap<&'static str, String> {
        self.page_sources()
            .filter(|(feature, each)| {
                feature.owner.is_none() && matches!(each.origin, Origin::Setting(_))
            })
            .filter_map(|(_, each)| Some((each.id, each.at(config)?)))
            .collect()
    }
    /// Refuses a server whose setting for a page's outside address isn't one: the log names the
    /// variable, never its value.
    pub(super) fn check_page_sources(&self, config: &Config) -> Result<()> {
        for (feature, each) in self.page_sources() {
            let Origin::Setting(name) = each.origin else {
                continue;
            };
            let production = config.environment.is_production();
            if config
                .setting(name)
                .is_some_and(|origin| !host_alone(&origin) && (production || !local(&origin)))
            {
                crate::foundation::observability::event(
                    "error",
                    "feature_env_invalid",
                    serde_json::json!({
                        "feature": feature.name,
                        "invalid": config.setting_variable(name),
                    }),
                );
                return Err(crate::Error::new("feature_env_invalid", 400));
            }
        }
        Ok(())
    }
}

/// Whether `origin` is `https://` and a host, nothing more.
fn host_alone(origin: &str) -> bool {
    let host = origin.strip_prefix("https://").unwrap_or_default();
    host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// Whether `origin` is `http://localhost:<port>`, nothing more.
fn local(origin: &str) -> bool {
    origin
        .strip_prefix("http://localhost:")
        .is_some_and(|port| {
            port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port > 0)
        })
}

/// Panics unless each of the page_sources has an id of its own, under its feature's name, and
/// an origin of `https://` and a host alone, or a setting its feature declares.
pub(crate) fn check(registry: &Registry) {
    let mut seen = std::collections::BTreeSet::new();
    for (feature, each) in registry.page_sources() {
        assert!(
            each.id.starts_with(&format!("{}.", feature.name)),
            "{} declares {} among its page_sources, which is not under its name",
            feature.name,
            each.id
        );
        assert!(
            seen.insert(each.id),
            "{} is declared twice among the page_sources",
            each.id
        );
        match each.origin {
            Origin::Fixed(origin) => assert!(
                host_alone(origin),
                "{}'s origin {origin} is not https:// and a host alone",
                each.id
            ),
            Origin::Setting(name) => assert!(
                feature.env.iter().any(|group| group.contains(&name)),
                "{}'s origin is in {name}, which {} doesn't declare in its env",
                each.id,
                feature.name
            ),
        }
    }
}

#[cfg(test)]
#[path = "../tests/backend/page_sources.rs"]
mod tests;
