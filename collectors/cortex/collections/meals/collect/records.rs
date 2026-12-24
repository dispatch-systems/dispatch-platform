//! The books a day's reading keeps from one pass to the next, with a page or without.
use super::*;
use std::collections::BTreeMap;

/// Each route's record at the revision it was read, what Timecard already held of the day,
/// and the routes the day's lists have named.
pub(super) struct Records<'a> {
    pub(super) scope: &'a Scope,
    kept: &'a [Itinerary],
    pub(super) started_at: i64,
    listed: HashSet<String>,
    routes: BTreeMap<String, (String, Itinerary)>,
}
impl<'a> Records<'a> {
    pub(super) fn new(scope: &'a Scope, kept: &'a [Itinerary]) -> Self {
        Self {
            scope,
            kept,
            started_at: now(),
            listed: HashSet::new(),
            routes: BTreeMap::new(),
        }
    }
    /// Takes a list as the day's latest, which names every route the lists before it did.
    pub(super) fn list(&mut self, candidates: &[Candidate]) -> Result<()> {
        let ids: HashSet<String> = candidates.iter().map(|c| c.id.clone()).collect();
        ensure(
            self.listed.is_subset(&ids),
            "cortex_membership_regressed",
            502,
        )?;
        self.listed = ids;
        Ok(())
    }
    /// How many routes have a record.
    pub(super) fn len(&self) -> usize {
        self.routes.len()
    }
    /// Whether `c`'s record is at the revision the list shows.
    pub(super) fn current(&self, c: &Candidate) -> bool {
        (self.routes.get(&c.id)).is_some_and(|(revision, _)| revision == &c.revision)
    }
    /// What Timecard already holds of `c`'s finished route, unchanged.
    pub(super) fn finished(&self, c: &Candidate) -> Option<&'a Itinerary> {
        finished(self.kept, c)
    }
    /// Keeps `c`'s route as read, or, when it changed after the list was read, drops its
    /// record: the next pass reads it at its new revision.
    pub(super) fn add(&mut self, c: &Candidate, read: Option<Itinerary>) {
        match read {
            Some(route) => self
                .routes
                .insert(c.id.clone(), (c.revision.clone(), route)),
            None => self.routes.remove(&c.id),
        };
    }
    /// Whether every route of the list has its record, at the revision the list shows.
    pub(super) fn whole(&self, candidates: &[Candidate]) -> bool {
        candidates.len() == self.routes.len() && candidates.iter().all(|c| self.current(c))
    }
    /// Whether the day is whole and changes no more, over with every route complete, so that
    /// no later list need confirm it.
    pub(super) fn settled(&self, candidates: &[Candidate]) -> bool {
        day_over(self.scope)
            && candidates.iter().all(|c| c.route_complete)
            && self.whole(candidates)
    }
    /// The day as its records have it, checked.
    pub(super) fn capture(self) -> Result<Capture> {
        let capture = Capture {
            scope: self.scope.clone(),
            started_at: self.started_at,
            finished_at: now(),
            itineraries: self.routes.into_values().map(|(_, route)| route).collect(),
        };
        capture.validate(self.scope)?;
        Ok(capture)
    }
}

#[cfg(test)]
#[path = "../../../tests/backend/collections/meals/records.rs"]
mod tests;
