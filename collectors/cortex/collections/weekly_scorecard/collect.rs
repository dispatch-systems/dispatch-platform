//! Collects one published scorecard week through the shared performance transport.
use super::capture::{Capture, Collection, DATASETS, POSTED_SIGNAL, Request};
use crate::{
    connection::{Driver, performance::Found},
    discovery::Scope,
    performance::Read,
};
use dispatch_core::{Result, collection::browser::Run, db::now};

/// Reads at once at most: every dataset of the week together, as many in flight as the
/// account's gate admits.
const LANES: usize = 14;

impl Driver {
    pub(crate) async fn collect_weekly_scorecard(
        &mut self,
        request: &Request,
        run: &Run<'_>,
    ) -> Result<(Capture, Scope)> {
        request.validate()?;
        self.in_scope(
            request,
            &request.scope_request(),
            run,
            |driver, request, scope, found, run| {
                Box::pin(driver.weekly_capture(request, scope, found, run))
            },
        )
        .await
    }
    async fn weekly_capture(
        &mut self,
        request: &Request,
        scope: &Scope,
        found: Found,
        run: &Run<'_>,
    ) -> Result<Capture> {
        let started_at = now();
        let reads = DATASETS
            .iter()
            .map(|dataset| {
                let (from, to) = request.interval(dataset)?;
                Ok(Read { dataset, from, to })
            })
            .collect::<Result<Vec<_>>>()?;
        let (company_id, dsp_code, datasets) = self
            .read_performance(scope, found, &request.dsp_abbreviation, &reads, LANES, run)
            .await?;
        let posted = datasets
            .iter()
            .find(|d| d.id == POSTED_SIGNAL)
            .is_some_and(|d| !d.rows.is_empty());
        let capture = Capture {
            version: 1,
            collection: Collection::WeeklyScorecard,
            week: request.week.clone(),
            station: request.station.clone(),
            company_id,
            dsp_code,
            started_at,
            finished_at: now().max(started_at),
            posted,
            datasets,
        };
        capture.validate_scope(request, scope)?;
        // Checked, the capture needs the browser no more.
        self.close_browser().await;
        Ok(capture)
    }
}
