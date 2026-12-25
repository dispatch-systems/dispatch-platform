//! A day's lists read outside a job, as the routes collection reads them: for a feature that
//! opens the DSP's Cortex browser only when it must (`readers::Reading::browser`), and reads
//! with the native reader it hands back, with no browser, until that reader fails.
use super::capture::{Lists, Request, fixture_in, fixture_scope};
use super::collect::ReadContext;
use super::native::Native;
use super::{Authority, Method};
use crate::{
    HOSTS,
    connection::{Tab, application},
    discovery::Scope,
};
use dispatch_core::{
    Error, Result,
    collection::{
        browser::{browseros, http::SignedIn, page::Page},
        metrics::Recorder,
    },
    foundation::config::Config,
};
use serde_json::json;

/// The DSP's Cortex browser as a feature opened it outside a job (`ProviderBrowser::browser`),
/// read as the routes collection reads it. In fixture mode no browser runs, and every day it
/// reads is the fixture's, as a job's is.
pub struct Browser {
    /// None in fixture mode.
    application: Option<Application>,
}
/// The application in the browser, as a job's driver holds its own.
struct Application {
    browser: browseros::Session,
    page: Page,
    origin: String,
    origins: Vec<String>,
}
impl Application {
    fn tab(&mut self) -> Tab<'_> {
        Tab {
            browser: &self.browser,
            page: &mut self.page,
            origin: &self.origin,
            origins: &self.origins,
        }
    }
}
/// What a read outside a job records: nothing anyone keeps.
fn unrecorded() -> Recorder {
    Recorder::new(&json!({}))
}
impl Browser {
    /// `browser` as `ProviderBrowser::browser` gives it, in a server with `config`: none only
    /// in fixture mode, where no browser runs. Without one otherwise, as once it has closed,
    /// there is nothing to read with (`browser_unavailable`).
    pub fn new(browser: Option<browseros::Session>, config: &Config) -> Result<Self> {
        let fixture = config.fixture && config.fixture_url.is_none();
        let application = match (browser, fixture) {
            (Some(browser), false) => {
                let (origin, origins) = application(config.fixture_url.as_deref());
                Some(Application {
                    page: Page::empty(browser.clone(), origin.clone()),
                    browser,
                    origin,
                    origins,
                })
            }
            (None, true) => None,
            _ => return Err(Error::new("browser_unavailable", 409)),
        };
        Ok(Self { application })
    }
    /// The scope of the day `request` names: the service area and provider it names, or
    /// found on Cortex as a job finds them.
    pub async fn scope(&mut self, request: &Request) -> Result<Scope> {
        match &mut self.application {
            Some(application) => application.tab().routes_scope(request, &unrecorded()).await,
            None => {
                request.validate()?;
                Ok(fixture_scope(request))
            }
        }
    }
    /// The browser's session, as it is now, as a native reader. The caller keeps it in place
    /// while reading, so throttling or cancellation cannot lose its cooldown. None in fixture
    /// mode, where there is no session.
    pub async fn reader(&self) -> Result<Option<Native>> {
        let Some(application) = &self.application else {
            return Ok(None);
        };
        let session = SignedIn::of(&application.browser, &application.origin, &HOSTS).await?;
        Native::new(&session).map(Some)
    }
    /// The lists of the day `request` names, in `scope`, after the native reader could not read
    /// them, and what read them as a job's metrics name it: the application's page, then its
    /// signatures or a move. None names it in fixture mode, as a fixture job names none. The
    /// application may change the browser's session meanwhile: `reader` carries it as it is.
    pub async fn read(
        &mut self,
        request: &Request,
        scope: &Scope,
        check: &Authority,
    ) -> Result<(Lists, Option<&'static str>)> {
        // The day's, as discovery checks what it finds: one its caller kept too.
        request.scope_request().validate_scope(scope)?;
        let Some(application) = &mut self.application else {
            return Ok((fixture_in(request, scope)?.lists, None));
        };
        let read = application
            .tab()
            .read_in_page(
                scope,
                &|_| Ok(Vec::new()),
                &Method::default(),
                &ReadContext {
                    metrics: &unrecorded(),
                    check,
                },
                &|_, _| async { Ok(()) },
            )
            .await?;
        read.lists.validate(request)?;
        Ok((read.lists, Some(read.method)))
    }
}

#[cfg(test)]
#[path = "../../tests/backend/collections/routes/browser.rs"]
mod tests;
