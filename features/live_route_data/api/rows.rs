//! The serialized row lives exactly as long as its immutable projection. Authorization,
//! cursors, viewer demand and totals are evaluated separately on every request.
use super::types::LiveMapRoute;
use serde::{Serialize, Serializer};
use serde_json::value::{RawValue, to_raw_value};
use std::{ops::Deref, sync::OnceLock};

#[derive(Serialize)]
pub struct Edits(String, i64, Vec<(usize, String, &'static str)>);

pub struct MapRow {
    route: LiveMapRoute,
    encoded: OnceLock<Option<Box<RawValue>>>,
}

impl Deref for MapRow {
    type Target = LiveMapRoute;

    fn deref(&self) -> &Self::Target {
        &self.route
    }
}

impl MapRow {
    pub fn new(route: LiveMapRoute) -> Self {
        Self {
            route,
            encoded: OnceLock::new(),
        }
    }

    pub fn edits(&self, next: &LiveMapRoute) -> Option<Edits> {
        if self.id != next.id
            || self.assignment_at != next.assignment_at
            || self.stops.len() != next.stops.len()
        {
            return None;
        }
        let mut changes = Vec::new();
        for (i, (before, after)) in self.stops.iter().zip(&next.stops).enumerate() {
            if before == after {
                continue;
            }
            if changes.len() == 32
                || before.id != after.id
                || before.number != after.number
                || before.pickup != after.pickup
                || before.position != after.position
                || before.reason != after.reason
                || before.address != after.address
                || before.exceptions.is_some()
                || after.exceptions.is_some()
            {
                return None;
            }
            changes.push((i, after.id.clone(), after.state));
        }
        Some(Edits(next.id.clone(), next.assignment_at, changes))
    }
}

impl Serialize for MapRow {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Avoid retaining disproportionately large addresses or exception lists.
        let row = self.encoded.get_or_init(|| {
            to_raw_value(&self.route)
                .ok()
                .filter(|v| v.get().len() <= 256 * (self.stops.len() + 1))
        });
        match row {
            Some(json) => json.serialize(serializer),
            None => self.route.serialize(serializer),
        }
    }
}
