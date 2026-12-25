//! The requests the server failed itself, answered with status 500, in the last hour: the time of
//! each and nothing else, in memory only, for the platform owner's list of what's broken.
use std::{collections::VecDeque, sync::Mutex};

const HOUR_MS: i64 = 60 * 60 * 1000;
/// The most kept, the newest: past it, how many more there were says nothing new.
const MOST: usize = 1000;

#[derive(Default)]
pub struct Faults(Mutex<VecDeque<i64>>);
impl Faults {
    /// Notes one answered at `at`.
    pub fn note(&self, at: i64) {
        let mut faults = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        if faults.len() == MOST {
            faults.pop_front();
        }
        faults.push_back(at);
    }
    /// How many there were in the hour before `now`.
    pub fn recent(&self, now: i64) -> usize {
        let mut faults = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        faults.retain(|at| now - at < HOUR_MS);
        faults.len()
    }
}
