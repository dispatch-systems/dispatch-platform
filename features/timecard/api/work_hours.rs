//! Minimal inputs for today's rolling hours and the dispatcher's planned starts.
use dispatch_core::text_enum;
use serde::Serialize;

text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/timecard/api/generated/"))]
    pub enum WorkAssignment { Working => "working", Backup => "backup", Off => "off", }
}

text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/timecard/api/generated/"))]
    pub enum WorkIssue {
        Unmatched => "unmatched", Incomplete => "incomplete", Punch => "punch",
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/timecard/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct WorkDriver {
    pub id: String,
    pub name: String,
    pub assignment: Option<WorkAssignment>,
    pub shift_start: Option<i32>,
    pub shift_end: Option<i32>,
    /// Prior six dates, oldest first, then today's completed work segments. Null is unknown.
    pub days: [Option<i32>; 7],
    pub issue: Option<WorkIssue>,
    pub clock_in: Option<i32>,
    pub clock_out: Option<i32>,
    /// UTC minute of the last clock-in or lunch return, only while on the clock.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub running_since: Option<i64>,
    /// Local minute at which the remaining allowance runs out for an open shift.
    pub deadline: Option<i32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/timecard/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct WorkHours {
    pub date: String,
    pub schedule_available: bool,
    /// Wall minutes before and after each clock change within reach of today's plans.
    pub clock_changes: Vec<(i32, i32)>,
    pub collected_at: Option<String>,
    pub drivers: Vec<WorkDriver>,
}
