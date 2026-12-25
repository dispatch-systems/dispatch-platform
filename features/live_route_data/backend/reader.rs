//! The live reader: today's routes at a DSP's station, read on the days, inside the window and as
//! often as its settings set, and kept as live route data.
//!
//! A read goes natively, with no browser: with the reader the last read left, or, as on a day's
//! first, one made from the session the DSP's last sign-in saved. With neither, or once that
//! reader fails, it opens the DSP's Cortex browser, reads the day as the routes collection does,
//! and keeps the native reader the browser hands back for the next. Cortex briefly unavailable fails a read with no browser, and only a few in a row open
//! one. A reader that fails on its first read after a browser handed it back leaves the next
//! reads to the browser for a while, so a native reading that keeps failing doesn't add a
//! failed read to every browser's. A native reader serves only the connection revision it was
//! taken under: replacing the DSP's Cortex credentials, or disabling the connection, ends it, and
//! a read taken under another revision is never kept. While the connection waits on its owner, as
//! once Cortex asks for a person, nothing is read. A read is kept only whole.
use super::settings;
use dispatch_core::{
    Code, Error, Result,
    collection::{browser::Pending, readers::Reading},
    db::Store,
    foundation::observability,
    manifest::{Counts, LiveReader, Schedule},
};
use dispatch_cortex::{
    self as cortex,
    discovery::Scope,
    routes::{self, Browser, Capture, Failure, Native, Request},
};
use serde_json::json;

/// Native reads in a row that may find Cortex unavailable, each failing without a browser,
/// before the next opens the browser anyway.
const UNAVAILABLE_READS: u32 = 2;
/// Reads that open the browser, once a reader a browser handed back fails its first read: that
/// read, and the next with no native read first. The read after them tries native again, as the
/// experiment's ladder tried native again every sixth poll.
const BROWSER_READS: u32 = 5;

/// What Routes refuses a day's save with for good: saving that day again never changes it, as
/// the DSP's station or Routes itself changed since it was read.
const NEVER_SAVED: &[Code] = &[
    Code::new("routes_scope_mismatch"),
    Code::new("routes_station_required"),
    Code::new("routes_day_not_available"),
    Code::new("routes_capture_invalid"),
    Code::new("routes_source_too_large"),
    Code::new("invalid_input"),
    Code::new("routes_off"),
];

/// Reads a DSP's routes live.
pub struct Routes;
pub static READER: Routes = Routes;
/// Its id: permanent, as each read's record is kept under it.
pub(crate) const ID: &str = "live_route_data.routes";

/// What the reader keeps in memory for a DSP between its reads: the native reader that reads
/// the day, and when the next read goes to the browser.
#[derive(Default)]
pub struct Held {
    native: Option<Handed>,
    ladder: Ladder,
}
/// A native reader a browser handed back, or made from the session a sign-in saved: the scope it
/// reads, and the revision of the DSP's Cortex connection it was taken under.
struct Handed {
    native: Native,
    scope: Scope,
    revision: i64,
}
impl Handed {
    /// Whether it reads the scope `request` names, under the connection's `revision` now.
    fn serves(&self, request: &Request, revision: i64) -> bool {
        self.revision == revision && request.scope_request().validate_scope(&self.scope).is_ok()
    }
}

/// When a read goes to the browser rather than natively.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Ladder {
    /// Native reads in a row that found Cortex unavailable.
    unavailable: u32,
    /// Whether the native reader came from the last browser and hasn't read since.
    fresh: bool,
    /// Reads still to open the browser without trying native first.
    browser_reads: u32,
}
impl Ladder {
    /// Whether this read tries the native reader first, when it holds one.
    fn native_first(&self) -> bool {
        self.browser_reads == 0
    }
    /// The native reader read the day whole.
    fn read_natively(&mut self) {
        self.unavailable = 0;
        self.fresh = false;
    }
    /// The native reader found Cortex unavailable: whether the read fails with no browser.
    fn unavailable(&mut self) -> bool {
        self.unavailable += 1;
        self.unavailable <= UNAVAILABLE_READS
    }
    /// The native reader failed otherwise: one fresh from a browser leaves the next reads to it.
    fn failed(&mut self) {
        if self.fresh {
            self.browser_reads = BROWSER_READS;
        }
    }
    /// A read opens the browser.
    fn browsing(&mut self) {
        self.browser_reads = self.browser_reads.saturating_sub(1);
    }
    /// The browser read the day and handed back a native reader.
    fn browsed(&mut self) {
        self.unavailable = 0;
        self.fresh = true;
    }
    /// A browser's reader may be throttled before its first complete read. Keep using
    /// that reader rather than reopening the browser during the same cooldown.
    fn throttled(&mut self) {
        self.unavailable = 0;
        self.browser_reads = 0;
    }
}

/// One whole read of today, and how it was read.
pub struct Read {
    capture: Capture,
    /// The revision of the DSP's Cortex connection it was read under.
    revision: i64,
    /// Whether it opened the DSP's browser.
    browser: bool,
    /// What read it and why native reading fell back, as a job's metrics name them.
    labels: Vec<&'static str>,
    /// What it met of throttling and what it reused of the read before (`Native::counts`).
    met: Counts,
}

impl Held {
    /// The day `request` names under the connection's `revision`: natively, or in the DSP's
    /// browser when that can't read it.
    async fn read(&mut self, reading: &Reading, request: &Request, revision: i64) -> Result<Read> {
        let check = authorize(&reading.state, &reading.dsp, request, revision);
        self.resume(reading, request, revision).await?;
        match self.read_native(request, revision, &check).await? {
            Ok(read) => Ok(read),
            Err(fallback) => browse(reading, request, revision, self, fallback, &check).await,
        }
    }
    /// Takes up the session the DSP's last sign-in saved where the reader it holds can't read
    /// `request`, as a new day's or after a restart, so the read starts with no browser. A
    /// request whose scope is still to be found needs one, and so do the reads left to it.
    async fn resume(&mut self, reading: &Reading, request: &Request, revision: i64) -> Result<()> {
        let held = (self.native.as_ref()).is_some_and(|handed| handed.serves(request, revision));
        if held || !self.ladder.native_first() {
            return Ok(());
        }
        if let Some(scope) = request.scope_request().named()?
            && let Some((session, revision)) = reading.saved_session(cortex::PROVIDER).await?
        {
            self.native = Some(Handed {
                native: Native::new(&session)?,
                scope,
                revision,
            });
        }
        Ok(())
    }

    /// The held reader's read, or why the browser should try; a throttled read keeps the
    /// reader in place and fails without a browser, as does one cancelled while it waits.
    async fn read_native(
        &mut self,
        request: &Request,
        revision: i64,
        check: &routes::Authority,
    ) -> Result<std::result::Result<Read, Option<&'static str>>> {
        let native = self.native.as_mut().filter(|handed| {
            (self.ladder.native_first() || handed.native.has_cooldown())
                && handed.serves(request, revision)
        });
        let fallback = if let Some(handed) = native {
            let native = &mut handed.native;
            let fallback = match native.read_checked(&handed.scope, request, check).await {
                Ok(capture) => {
                    self.ladder.read_natively();
                    let revision = handed.revision;
                    return Ok(Ok(Read {
                        capture,
                        revision,
                        browser: false,
                        labels: vec![routes::NATIVE],
                        met: native.counts(),
                    }));
                }
                Err(failure) => {
                    let label = failure.label();
                    match failure {
                        // A throttle is no reason to replace this session or open a page.
                        Failure::Stopped(error) => {
                            self.native = None;
                            return Err(error);
                        }
                        Failure::Throttled(error) => {
                            self.ladder.throttled();
                            return Err(error);
                        }
                        // Cortex briefly unavailable keeps the reader for the next read.
                        Failure::Unavailable(error) if self.ladder.unavailable() => {
                            return Err(error);
                        }
                        Failure::Unavailable(_) => {}
                        _ => self.ladder.failed(),
                    }
                    label
                }
            };
            Some(fallback)
        } else {
            None
        };
        // Another way of reading may renew the browser's session. Let its reader
        // replace this one; a read cancelled before here still holds the old one.
        self.native = None;
        self.ladder.browsing();
        Ok(Err(fallback))
    }

    /// Install a browser's reader before awaiting it: even its first read can be
    /// throttled or cancelled. An incomplete capture is never handed back for keeping.
    async fn read_fresh(
        &mut self,
        native: Native,
        scope: Scope,
        revision: i64,
        request: &Request,
        check: &routes::Authority,
    ) -> Result<std::result::Result<Read, &'static str>> {
        self.native = Some(Handed {
            native,
            scope,
            revision,
        });
        let handed = self.native.as_mut().expect("installed native reader");
        let native = &mut handed.native;
        let fallback = match native.read_checked(&handed.scope, request, check).await {
            Ok(capture) => {
                self.ladder.browsed();
                return Ok(Ok(Read {
                    capture,
                    revision,
                    browser: true,
                    labels: vec![routes::NATIVE],
                    met: native.counts(),
                }));
            }
            Err(Failure::Stopped(error)) => {
                self.native = None;
                return Err(error);
            }
            Err(Failure::Throttled(error)) => {
                self.ladder.throttled();
                return Err(error);
            }
            Err(failure) => failure.label(),
        };
        self.native = None;
        Ok(Err(fallback))
    }
}

impl LiveReader for Routes {
    type Held = Held;
    type Read = Read;
    fn id(&self) -> &'static str {
        ID
    }
    /// Its settings' schedule, while Routes keeps the DSP's route data at a station and its
    /// Cortex connection may be read with: none else.
    fn schedule(&self, db: &Store, dsp: &str) -> Result<Option<Schedule>> {
        let routes = db.feature_enabled(dsp, dispatch_routes::FEATURE.switch.id)?;
        if !routes
            || db.profile(dsp)?.station_code.is_empty()
            || db.readable_revision(dsp, cortex::PROVIDER)?.is_none()
        {
            return Ok(None);
        }
        settings::collection(db, dsp)?.schedule().map(Some)
    }
    fn read<'a>(&'a self, reading: &'a Reading, held: &'a mut Held) -> Pending<'a, Read> {
        Box::pin(async move {
            let dsp = reading.dsp.clone();
            let (request, revision) = reading
                .state
                .read(move |db| {
                    let request = dispatch_routes::live_request(db, &dsp)?;
                    // One disabled, or waiting on its owner, is not read: enabled again since,
                    // under a revision this read didn't see, it's the next read's.
                    let revision = db
                        .readable_revision(&dsp, cortex::PROVIDER)?
                        .ok_or_else(|| Error::new("connection_required", 409))?;
                    Ok((request, revision))
                })
                .await?;
            match held.read(reading, &request, revision).await {
                Err(error) if error.is(Code::CaptchaRequired) => Err(reading
                    .state
                    .left_to_owner(&reading.dsp, cortex::PROVIDER, revision)
                    .await),
                read => read,
            }
        })
    }
    /// A day's first read empties live route data of the day before.
    fn started<'a>(&'a self, reading: &'a Reading, _: &'a Read) -> Pending<'a, ()> {
        Box::pin(dispatch_routes::clear_live(&reading.state, &reading.dsp))
    }
    /// Keeps a read still under the connection's revision it was taken under, as it's written:
    /// never one read with credentials since replaced, or after the connection was disabled
    /// (`connection_changed`).
    fn kept<'a>(&'a self, reading: &'a Reading, read: Read) -> Pending<'a, Counts> {
        Box::pin(async move {
            let (state, dsp) = (&reading.state, &reading.dsp);
            let kept = dispatch_routes::keep_live(state, dsp, read.capture, read.revision).await?;
            let mut counts = kept.counts();
            if read.browser {
                counts.push(("browser", 1));
            }
            counts.extend(read.labels.into_iter().map(|label| (label, 1)));
            counts.extend(read.met);
            Ok(counts)
        })
    }
    /// The day is saved into historical route data if the DSP chose so, and live route data is
    /// emptied once it is: the day is historical route data's then, as the saved read or one
    /// collected later. Unsaved, live route data keeps it until the next day starts. A save
    /// refused for good, as the DSP's station changed since the day was read, ends the day
    /// unsaved, logged with its code; any other failure is the stop's, which is asked again,
    /// saving nothing twice and emptying what's left (`save_and_clear_live`).
    fn stopped<'a>(&'a self, reading: &'a Reading) -> Pending<'a, ()> {
        Box::pin(async move {
            let dsp = reading.dsp.clone();
            let collection = reading
                .state
                .read(move |db| settings::collection(db, &dsp))
                .await?;
            if !collection.save_to_history {
                return Ok(());
            }
            match dispatch_routes::save_and_clear_live(&reading.state, &reading.dsp).await {
                Err(error) if error.is_any(NEVER_SAVED) => {
                    observability::event(
                        "warn",
                        "live_route_data.not_saved",
                        json!({"dspId":reading.dsp,"day":reading.day.to_string(),"error":error.code}),
                    );
                    Ok(())
                }
                saved => saved.map(drop),
            }
        })
    }
}

/// Recheck the current connection and scope after a provider wait, before its copied
/// session can admit another request. Publication's guard remains a separate check.
fn authorize(
    state: &std::sync::Arc<dispatch_core::State>,
    dsp: &str,
    request: &Request,
    revision: i64,
) -> impl Fn() -> Pending<'static, ()> + Send + Sync + 'static {
    let (state, dsp, request) = (state.clone(), dsp.to_owned(), request.clone());
    move || {
        let (state, dsp, request) = (state.clone(), dsp.clone(), request.clone());
        Box::pin(async move {
            state
                .read(move |db| {
                    db.ensure_dsp_active(&dsp)?;
                    dispatch_core::ensure(crate::enabled(db, &dsp)?, "feature_disabled", 409)?;
                    dispatch_core::ensure(
                        db.readable_revision(&dsp, cortex::PROVIDER)? == Some(revision),
                        "connection_changed",
                        409,
                    )?;
                    let current = dispatch_routes::live_request(db, &dsp)?;
                    dispatch_core::ensure(current == request, "routes_scope_mismatch", 409)
                })
                .await
        })
    }
}

/// Today's routes read in the DSP's Cortex browser, and the scope they were read in. The browser
/// is the reader's alone while it reads, and closes after.
async fn browse(
    reading: &Reading,
    request: &Request,
    revision: i64,
    held: &mut Held,
    fallback: Option<&'static str>,
    check: &routes::Authority,
) -> Result<Read> {
    let open = reading.browser(cortex::PROVIDER).await?;
    let read = async {
        let mut browser = Browser::new(open.browser().await, &reading.state.config)?;
        let scope = browser.scope(request).await?;
        let mut labels: Vec<_> = fallback.into_iter().collect();
        if let Some(native) = browser.reader().await? {
            match held
                .read_fresh(native, scope.clone(), revision, request, check)
                .await?
            {
                Ok(mut read) => {
                    labels.extend(read.labels);
                    labels.dedup();
                    read.labels = labels;
                    return Ok(read);
                }
                Err(fallback) => labels.push(fallback),
            }
        }
        let day = browser.read(request, &scope, check).await?;
        held.ladder.browsed();
        held.native = day.native.map(|native| Handed {
            native,
            scope,
            revision,
        });
        labels.extend(day.fallback);
        labels.dedup();
        labels.extend(day.method);
        Ok(Read {
            capture: day.capture,
            revision,
            browser: true,
            labels,
            met: Counts::new(),
        })
    }
    .await;
    open.close().await;
    read
}

#[cfg(test)]
#[path = "../tests/backend/reader.rs"]
mod tests;
