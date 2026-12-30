//! What Schedules exposes to every other feature and agent tool: `scheduled_shifts`, through its
//! contract (`dispatch_shifts_contract`).
use crate::{
    ShiftsStore,
    backend::storage::{bind_week_request, week_request},
};
use dispatch_core::{
    Result,
    db::{FromRow, Row, Store, millis},
    foundation::validate,
    manifest::people::Source,
};
use dispatch_shifts_contract::{Day, Kind, ScheduledShifts, Shift};
use rusqlite::params;

/// An assignment as the contract gives it: none for one of a kind or shift type it doesn't know.
struct Listed(Option<Shift>);
impl FromRow for Listed {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let (shift_type, kind): (String, String) = (row.get("shift_type")?, row.get("kind")?);
        let kind = match (shift_type.as_str(), kind.as_str()) {
            // Amazon assigns a driver's unavailable day as PRIMARY as well as TIMEOFF.
            ("UNAVAILABLE", _) | ("REGULAR", "TIMEOFF") => Kind::Off,
            ("REGULAR", "PRIMARY") => Kind::Working,
            ("REGULAR", "BACKUP") => Kind::Backup,
            _ => return Ok(Self(None)),
        };
        Ok(Self(Some(Shift {
            driver_id: row.get("transporter_id")?,
            driver_name: row.get("driver_name")?,
            kind,
            shift_name: row.get("shift_name")?,
            start_minute: row.get("start_min")?,
            end_minute: row.get("end_minute")?,
            published: row.get::<Option<String>>("state")?.as_deref() == Some("PUBLISH"),
        })))
    }
}

/// Schedules' scheduled shifts, as its contract says.
pub(crate) struct Exposed;
pub(crate) static EXPOSED: Exposed = Exposed;

impl ScheduledShifts for Exposed {
    fn source(&self) -> Source {
        dispatch_cortex::SOURCE
    }
    fn day(&self, db: &Store, dsp: &str, day: &str) -> Result<Option<Day>> {
        validate::date(day)?;
        let db = db.shifts_db(dsp)?;
        // The newest read holding the day, at the service area it read: an assignment kept
        // from a station the DSP has left isn't that read's.
        let Some((service_area, read_at)) = db.one_as::<(String, String)>(
            "SELECT service_area_id,collected_at FROM shift_runs WHERE week_start<=?1 \
             AND week_end>=?1 ORDER BY collected_at DESC LIMIT 1",
            [day],
        )?
        else {
            return Ok(None);
        };
        let shifts = db
            .query_as::<Listed>(
                "SELECT transporter_id,driver_name,kind,shift_type,shift_name,start_min,\
                 start_max+duration_max end_minute,state \
                 FROM shift_assignments WHERE listed=1 AND status='ACTIVE' \
                 AND service_area_id=? AND date=? ORDER BY start_min,driver_name,mapping_id",
                params![service_area, day],
            )?
            .into_iter()
            .filter_map(|listed| listed.0)
            .collect();
        Ok(Some(Day {
            read_at: millis(&read_at).unwrap_or_default(),
            shifts,
        }))
    }
    fn read_again(&self, db: &Store, dsp: &str, key: &str) -> Result<()> {
        // What a read needs of the DSP's profile, checked as it's queued rather than as it runs.
        bind_week_request(db, dsp)?;
        // Under a name of its own among the DSP's jobs, so a caller's key is never another's.
        let key = format!("scheduled_shifts:{key}");
        let read = (key, dispatch_cortex::PROVIDER, week_request());
        db.enqueue_batch(dsp, None, &[read])?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/backend/exposed.rs"]
mod tests;
