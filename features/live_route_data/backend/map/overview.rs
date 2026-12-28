//! Only stops from verified itinerary reads of this roster. The overview never
//! contacts the provider and cannot authorize an itinerary or parcel lookup.
use super::{READER, SWITCH, current, missing};
use crate::api::types::{LiveMapRoute, LiveMapStop, LiveOverview, LiveRouteDetail, LiveStop};
use dispatch_core::{Result, State, accounts::Context, db::Store, manifest::LiveReader};
use std::{collections::BTreeMap, sync::Arc};

const MAX_STOPS: usize = 65_536;

#[derive(Default)]
pub(super) struct Index {
    routes: BTreeMap<String, Arc<LiveMapRoute>>,
    cursor: String,
    counts: [usize; 3],
}

fn point(stop: &LiveStop) -> LiveMapStop {
    let issue = stop.packages.iter().find(|p| p.status == "issue");
    let state = if issue.is_some() {
        "issue"
    } else if !stop.packages.is_empty()
        && stop.packages.iter().all(|p| {
            p.status == "delivered"
                || (p.task.as_deref() == Some("PICK_UP") && p.status == "picked_up")
        })
    {
        "completed"
    } else {
        "left"
    };
    LiveMapStop {
        id: stop.id.clone(),
        number: stop.number,
        address: stop.address.clone(),
        position: stop.position.clone(),
        state,
        reason: issue.and_then(|p| p.reason.clone()),
    }
}

fn bucket(stop: &LiveMapStop) -> usize {
    match stop.state {
        "issue" => 2,
        "completed" => 1,
        _ => 0,
    }
}

impl Index {
    pub(super) fn remember(&mut self, detail: &LiveRouteDetail, assignment_at: i64) {
        self.cursor.clone_from(&detail.cursor);
        if let Some(old) = self.routes.remove(&detail.id) {
            for stop in &old.stops {
                self.counts[bucket(stop)] -= 1;
            }
        }
        // Keep coverage honest under pressure. Never publish part of a route.
        if self.counts.iter().sum::<usize>() + detail.stops.len() > MAX_STOPS {
            return;
        }
        let stops: Vec<_> = detail.stops.iter().map(point).collect();
        for stop in &stops {
            self.counts[bucket(stop)] += 1;
        }
        self.routes.insert(
            detail.id.clone(),
            Arc::new(LiveMapRoute {
                id: detail.id.clone(),
                assignment_at,
                stops,
            }),
        );
    }
}

pub(crate) fn read(
    db: &Store,
    state: &State,
    member: &Context,
    view: &str,
    after: Option<&str>,
) -> Result<LiveOverview> {
    if !member.has(SWITCH) {
        return Err(missing());
    }
    let dsp = &member.dsp.id;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
    let roster = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
    let index = roster.overview.lock().expect("stop overview");
    let cursor = format!("{}:{}:{}", roster.updated, view, index.cursor);
    let [left, completed, issues] = index.counts;
    let loaded = index.routes.len();
    let routes = (view != "drivers" && after != Some(&cursor))
        .then(|| index.routes.values().cloned().collect::<Vec<_>>());
    drop(index);
    Ok(LiveOverview {
        updated_at: roster.updated,
        cursor,
        loaded,
        left,
        completed,
        issues,
        routes: routes.map(|rows| {
            rows.into_iter()
                .map(|r| LiveMapRoute {
                    id: r.id.clone(),
                    assignment_at: r.assignment_at,
                    stops: r
                        .stops
                        .iter()
                        .filter(|p| view == "all" || p.state == "issue")
                        .cloned()
                        .collect(),
                })
                .collect()
        }),
    })
}
