//! Cortex Routes measures the whole route, including work done by helpers.
//! An itinerary's plan and even its first route can describe different work.
use super::{HashMap, Lists, LiveRoutePace, Value, count, text, unique_rows};
use dispatch_core::foundation::clock;

pub(super) struct Plans<'a> {
    by_id: HashMap<&'a str, &'a Value>,
}

impl<'a> Plans<'a> {
    pub(super) fn new(lists: &'a Lists) -> Self {
        let routes = &lists.route_summaries["rmsRouteSummaries"];
        let scope = &lists.scope;
        let day = clock::date(&scope.date)
            .map(|d| serde_json::json!([d.year(), d.month(), d.day()]))
            .unwrap_or_default();
        let scoped = routes.as_array().into_iter().flatten().filter(|r| {
            r["companyId"] == scope.provider
                && r["serviceAreaId"] == scope.service_area_id
                && (r["localDate"].is_null() || r["localDate"] == day)
        });
        let codes = unique_rows(scoped.clone(), "routeCode");
        let by_id = unique_rows(scoped, "routeId")
            .into_iter()
            .filter_map(|(id, row)| {
                let route = row?;
                let code = route["routeCode"].as_str()?;
                (!id.is_empty() && !code.is_empty() && codes.get(code)?.is_some())
                    .then_some((id, route))
            })
            .collect();
        Self { by_id }
    }

    pub(super) fn for_driver(&self, row: &Value) -> (LiveRoutePace, Vec<LiveRoutePace>) {
        let mut primary = LiveRoutePace {
            route: text(&row["routeCode"]),
            pace: None,
            delta: None,
            planned: None,
        };
        let mut assists = Vec::new();
        for reference in row["routes"].as_array().into_iter().flatten() {
            let Some(route) = self.assigned(reference, row) else {
                continue;
            };
            // A finished route can still carry its last active risk status.
            // Reserve null for unconfirmed assignments, even without a risk.
            let status = match route["routeStatus"].as_str() {
                Some("COMPLETE" | "COMPLETED") => "COMPLETE".to_owned(),
                _ => text(&route["progressStatus"]).unwrap_or_else(|| "UNKNOWN".to_owned()),
            };
            let progress = &route["routeDeliveryProgress"];
            let completed = count(&progress["completedStops"]);
            let planned =
                count(&progress["plannedCompletedStops"]).filter(|_| status != "COMPLETE");
            let stops = &row["stopProgress"];
            let same_stops = completed.is_some()
                && completed == count(&stops["completed"])
                && count(&progress["totalStops"])
                    .is_some_and(|n| Some(n) == count(&stops["total"]));
            let pace = LiveRoutePace {
                route: text(&route["routeCode"]),
                pace: Some(status),
                delta: completed.zip(planned).map(|(done, plan)| done - plan),
                planned: planned.filter(|_| same_stops),
            };
            if pace.route == primary.route {
                primary = pace;
            } else {
                assists.push(pace);
            }
        }
        (primary, assists)
    }

    // The two lists can straddle a reassignment. Only the same itinerary and
    // transporter on both sides can use a plan, even if the code hasn't changed.
    fn assigned(&self, reference: &Value, row: &Value) -> Option<&Value> {
        let route = self.by_id.get(reference["routeId"].as_str()?)?;
        if reference["routeCode"] != route["routeCode"] {
            return None;
        }
        route["transporters"]
            .as_array()?
            .iter()
            .any(|t| {
                t["transporterId"] == row["transporterId"] && t["itineraryId"] == row["itineraryId"]
            })
            .then_some(*route)
    }
}
