//! Scheduled Shifts, as any feature or agent tool uses it without depending on Schedules:
//! who Amazon's Scheduling has on a day, on a shift, a backup for one or off, as Schedules
//! last read it, and when that was, and a read of it now for one who needs it fresh. Schedules
//! exposes it as `scheduled_shifts`.
use dispatch_core::{Result, db::Store, manifest::people::Source};

/// Reads a DSP's scheduled shifts, as Schedules keeps them.
pub trait ScheduledShifts: Send + Sync {
    /// The source whose IDs name its drivers, to find them among the DSP's people.
    fn source(&self) -> Source;
    /// Everyone scheduled on `day`, YYYY-MM-DD in the DSP's own time, as the newest read
    /// holding it listed them: none while no read holds the day, which is unknown then, not
    /// empty. A day that isn't YYYY-MM-DD is refused with `invalid_date`.
    fn day(&self, db: &Store, dsp: &str, day: &str) -> Result<Option<Day>>;
    /// Queues a read of the schedule now, as nobody's, under the caller's own `key` for it:
    /// one whose key was queued before queues nothing more, and no other job of the DSP's
    /// shares it. A read takes the week holding the day it runs and the week after: a day of
    /// those read since has a later `read_at`, which is how the caller sees it done, and no
    /// other day's changes; a read that fails leaves each as it was.
    /// Refused as queueing any collection is: while Amazon isn't connected
    /// (`connection_required`), the DSP's station isn't set (`shifts_station_required`,
    /// `shifts_abbreviation_required`), or too many wait (`queue_full`). Inside a write.
    fn read_again(&self, db: &Store, dsp: &str, key: &str) -> Result<()>;
}

/// A day as Schedules last read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    /// When that read finished, in milliseconds since the epoch.
    pub read_at: i64,
    /// Each assignment of the day, the earliest start first, then by driver.
    pub shifts: Vec<Shift>,
}

/// One driver's assignment on a day. A driver may have several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shift {
    /// The driver's ID in `source`.
    pub driver_id: String,
    /// Their name, as the schedule gives it.
    pub driver_name: Option<String>,
    pub kind: Kind,
    /// The shift's name, as the DSP named it in Scheduling.
    pub shift_name: String,
    /// When it starts, in minutes after the day's midnight: the earliest it may.
    pub start_minute: i64,
    /// Latest scheduled end, including variable starts and lengths. May fall after midnight.
    pub end_minute: i64,
    /// Whether the schedule holding it is published, so the driver sees it.
    pub published: bool,
}

/// How a driver is scheduled. An assignment of a kind or shift type Amazon adds later is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On the shift.
    Working,
    /// A backup for it.
    Backup,
    /// Off: time they can't work, however Amazon assigns it.
    Off,
}

/// What reads the DSP's scheduled shifts: only while Schedules is on there.
pub fn for_dsp(db: &Store, dsp: &str) -> Result<Option<&'static dyn ScheduledShifts>> {
    dispatch_core::manifest::exposes::for_dsp::<dyn ScheduledShifts>(db, dsp)
}
