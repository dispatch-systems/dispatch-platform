//! A day's meals read with no page, with the account's session.
use super::*;
use crate::collections::routes::Failure;
use std::sync::Mutex;

impl Driver {
    /// The day read with no page, with the account's session, or why it was not: what
    /// `Failure::label` calls it. Each pass reads the day's list and the itineraries of the
    /// routes whose record is missing or out of date, a few at a time at the account's gate,
    /// and the meal rules read each response here, keeping only its meal evidence. It ends
    /// with a list that shows every record at its latest revision, as the passes with a page
    /// do. Throttled past what a read waits, or its authority gone, the collection ends.
    pub(super) async fn natively<F, Fut>(
        &self,
        scope: &Scope,
        kept: &[Itinerary],
        context: &Context<'_>,
        progress: &F,
    ) -> Result<std::result::Result<Value, &'static str>>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let Context {
            metrics,
            live,
            check,
        } = *context;
        let told = |fault: rules::Fault| {
            metrics.detail(&fault.reason);
            Error::new(fault.code, 502)
        };
        let mut native = self.native().await?;
        let mut records = Records::new(scope, kept);
        // Six passes read routes, as with a page, and a seventh only confirms the sixth's:
        // each pass's list is what shows the one before it left every record current.
        for pass in 0..=6 {
            let message = match pass {
                0 => "Reading meal evidence".to_owned(),
                _ => format!("Checking source changes (pass {pass})"),
            };
            progress(if pass == 0 { 10 } else { 85 }, message).await?;
            // The list as this pass finds it, as the rules read it, and of its routes those
            // whose itinerary is asked for.
            let listed = Mutex::new(None);
            let wanted = |summaries: &Value| {
                let read = rules::candidates(summaries, scope);
                let ask = (read.iter().flatten())
                    .filter(|c| {
                        pass < 6
                            && !records.current(c)
                            && !c.meals.is_empty()
                            && records.finished(c).is_none()
                    })
                    .map(|c| (c.id.clone(), c.transporter_id.clone()))
                    .collect();
                *listed.lock().expect("the day's list") = Some(read);
                Ok(ask)
            };
            let itineraries = match native.read_some(scope, check, &wanted).await {
                Ok(itineraries) => itineraries,
                Err(Failure::Throttled(error) | Failure::Stopped(error)) => return Err(error),
                Err(failure) => return Ok(Err(failure.label())),
            };
            let candidates = (listed.into_inner().expect("the day's list"))
                .ok_or_else(|| Error::new("cortex_content_incomplete", 502))?
                .map_err(told)?;
            records.list(&candidates)?;
            let stale = candidates.iter().any(|c| !records.current(c));
            if let Some(live) = live {
                if pass == 0 {
                    live.start_cortex(scope, drivers(&candidates)).await?;
                } else if stale {
                    live.cortex_drivers(drivers(&candidates)).await?;
                }
            }
            let mut read = Vec::new();
            for c in candidates.iter().filter(|c| !records.current(c)) {
                if let Some(route) = self.answered_by_list(&records, c, metrics) {
                    read.push((c.clone(), Ok(route)));
                }
            }
            // Each response is text only while the rules read it, away from the threads
            // serving requests; nothing of it but its meal evidence is kept.
            let asked: Vec<_> = (itineraries.into_iter())
                .filter_map(|i| {
                    let c = candidates.iter().find(|c| c.id == i.id)?;
                    Some((c.clone(), i.detail))
                })
                .collect();
            let of = scope.clone();
            read.extend(
                tokio::task::spawn_blocking(move || {
                    (asked.into_iter())
                        .map(|(c, detail)| {
                            let evidence = match detail.text() {
                                Ok(text) => rules::detail(&text, &c, &of),
                                Err(_) => Err(rules::Fault::unread()),
                            };
                            (c, evidence)
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .map_err(|_| Error::new("cortex_content_incomplete", 502))?,
            );
            for (c, evidence) in read {
                match evidence {
                    Ok(mut route) => {
                        route.source_url = Some(self.meal_url(scope, Some(&c)));
                        if let Some(live) = live {
                            live.route(scope, records.started_at, &route).await?;
                        }
                        records.add(&c, Some(route));
                    }
                    // A meal swipe landed after the list was read. The next pass reads this
                    // route at its new revision.
                    Err(fault) if fault.code == codes::CORTEX_SOURCE_CHANGED.as_str() => {
                        records.add(&c, None);
                    }
                    Err(fault) => return Err(told(fault)),
                }
            }
            // A finished day changes no more; any other is done once a list read after its
            // records shows them all as they are.
            if records.settled(&candidates) || (!stale && records.whole(&candidates)) {
                let capture = records.capture()?;
                progress(95, "Validating meal publication".into()).await?;
                return Ok(Ok(serde_json::to_value(capture)?));
            }
        }
        Err(Error::new("cortex_source_changed", 502))
    }
}
