//! The station and day a Cortex collection covers, resolved from what it was asked for.
pub(crate) mod known;
mod scope;

pub use scope::{CollectionRequest, Discovery, Scope};

use crate::{codes, connection::Tab};
use dispatch_core::{
    Code, Error, Result,
    collection::{browser::page::call, metrics::Recorder},
    db::s,
    ensure,
};
use serde_json::json;
use std::time::Duration;
use tokio::time::{Instant, sleep};
// The page is between documents or signing in again; ask it again.
const PAGE_NOT_READY: &[dispatch_core::Code] = &[
    dispatch_core::Code::BrowserNavigationPending,
    dispatch_core::Code::BrowserScriptFailed,
    dispatch_core::Code::VerificationRequired,
];

const DISCOVER: &str = include_str!("../scripts/discovery.js");

/// What Cortex says of a station on a day.
pub(crate) enum Discovered {
    Scope(Scope),
    /// It names no company there, as before the day's routes are planned: the station's service
    /// area alone.
    Unplanned(String),
}
impl Discovered {
    pub(crate) fn scope(self) -> Result<Scope> {
        match self {
            Self::Scope(scope) => Ok(scope),
            Self::Unplanned(_) => Err(Error::new(codes::CORTEX_PROVIDER_AMBIGUOUS.as_str(), 502)),
        }
    }
}

impl Tab<'_> {
    pub(crate) async fn resolve_scope(
        &mut self,
        request: &CollectionRequest,
        metrics: &Recorder,
    ) -> Result<Scope> {
        self.discover(request, metrics).await?.scope()
    }
    pub(crate) async fn discover(
        &mut self,
        request: &CollectionRequest,
        metrics: &Recorder,
    ) -> Result<Discovered> {
        let discovery = match request {
            CollectionRequest::Scoped(scope) => {
                return scope.validate().map(|()| Discovered::Scope(scope.clone()));
            }
            CollectionRequest::Discover(discovery) => discovery,
        };
        discovery.scope("discovery", "discovery")?;
        self.ensure_page().await?;
        let path = |area: Option<&str>| {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query
                .append_pair("navMenuVariant", "external")
                .append_pair("selectedDay", &discovery.date);
            if let Some(area) = area {
                query.append_pair("serviceAreaId", area);
            }
            format!(
                "{}/operations/execution/itineraries?{}",
                self.origin,
                query.finish()
            )
        };
        self.page.start_navigation(&path(None)).await?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut area = None;
        let mut last_error = "cortex_content_incomplete".to_owned();
        let mut unplanned = None;
        while Instant::now() < deadline {
            unplanned = None;
            let result = async {
                let frame = self.page.frame().await?;
                let url = url::Url::parse(s(&frame, "url"))
                    .map_err(|_| Error::new("cortex_content_incomplete", 502))?;
                ensure(
                    url.origin().ascii_serialization() == self.origin,
                    "verification_required",
                    409,
                )?;
                let input = json!({"origin":self.origin,"request":discovery});
                self.browser
                    .evaluate(&self.page.id, &call(DISCOVER, &input))
                    .await
            }
            .await;
            match result {
                Ok(value) if value.get("scope").is_some() => {
                    let scope: Scope = serde_json::from_value(value["scope"].clone())?;
                    request.validate_scope(&scope)?;
                    return Ok(Discovered::Scope(scope));
                }
                Ok(value) if value.get("serviceAreaId").is_some() => {
                    let found = s(&value, "serviceAreaId");
                    discovery.scope(found, "discovery")?;
                    if area.as_deref() != Some(found) {
                        self.page.start_navigation(&path(Some(found))).await?;
                        area = Some(found.to_owned());
                        metrics.detail("scope_navigation");
                    } else {
                        metrics.detail("scope_settling");
                    }
                }
                Ok(value) => {
                    let error = s(&value, "error");
                    let reason = s(&value, "reason");
                    metrics.detail(reason);
                    // The page it was read from is the one asked for in the station's area.
                    if reason == "provider_none" {
                        unplanned.clone_from(&area);
                    }
                    if Code::text_is_any(
                        error,
                        &[
                            codes::CORTEX_TIMEZONE_MISMATCH,
                            codes::CORTEX_SOURCE_TOO_LARGE,
                        ],
                    ) {
                        return Err(Error::new(error, 502));
                    }
                    last_error = if Code::text_is_any(
                        error,
                        &[
                            codes::CORTEX_STATION_UNAVAILABLE,
                            codes::CORTEX_PROVIDER_AMBIGUOUS,
                            codes::CORTEX_SCOPE_MISMATCH,
                        ],
                    ) {
                        error
                    } else {
                        "cortex_content_incomplete"
                    }
                    .into();
                }
                Err(error) if error.is_any(PAGE_NOT_READY) => {
                    metrics.detail(&error.code);
                    last_error = error.code
                }
                Err(error) => return Err(error),
            }
            sleep(Duration::from_millis(300)).await;
        }
        unplanned
            .map(Discovered::Unplanned)
            .ok_or_else(|| Error::new(&last_error, 502))
    }
}
