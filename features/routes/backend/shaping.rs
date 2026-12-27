//! Capture shaping, prepared itinerary models and JSON field conversions.
use super::{
    rows::{
        BreakRow, DayRow, StopRow, TaskRow, UnknownStopRow, break_rows, departed, flatten,
        inactive_rows, stop_rows, unknown_stop_rows,
    },
    wire,
    work_phones::digits,
};
use dispatch_core::{Error, Result};
use dispatch_cortex::routes::{Capture, ItineraryCapture};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// One itinerary's own rows, and its driver's record: what the day's list gives of it alone,
/// which is all live route data keeps, or with its response.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItineraryRows {
    pub(super) id: String,
    pub(super) transporter_id: String,
    pub(super) columns: Vec<(String, Value)>,
    pub(super) breaks: Vec<BreakRow>,
    pub(super) day: DayRow,
    pub(super) person: Value,
}
/// One itinerary of a day to store, shaped ahead of its insert: its own rows, and what only its
/// response has.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedItinerary {
    #[serde(flatten)]
    pub(super) rows: ItineraryRows,
    pub(super) stops: Vec<StopRow>,
    pub(super) tasks: Vec<TaskRow>,
    /// Tasks Amazon removed from the route, which only its own view shows.
    pub(super) inactive: Vec<TaskRow>,
    pub(super) unknown_stops: Vec<UnknownStopRow>,
    pub(super) addresses: Vec<Value>,
}
/// An identifier a row can carry: printable text of a bounded length. Amazon's task and
/// stop ids mix letters, digits and punctuation.
pub fn identifier(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && !value.chars().any(|c| c.is_control())
        && !value.trim().is_empty()
}
/// An epoch time as the API sends it: milliseconds, or seconds for older fields.
pub fn stamp(value: &Value) -> Option<i64> {
    let number = value.as_f64()?;
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    Some(if number < 100_000_000_000.0 {
        (number * 1000.0).round() as i64
    } else {
        number.round() as i64
    })
}
pub(super) fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.chars().take(512).collect()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}
pub(super) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}
pub(super) fn integer(value: &Value) -> Option<i64> {
    number(value).map(|n| n.round() as i64)
}
pub(super) fn flag(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}
/// What shaping an itinerary needs from the day's list: each itinerary's summary and
/// the drivers it names.
pub struct Shaper {
    summaries: Map<String, Value>,
    people: HashMap<String, Value>,
}
impl Shaper {
    pub fn new(summaries: &Value) -> Self {
        let mut people = HashMap::new();
        for person in summaries["transporters"].as_array().into_iter().flatten() {
            if let Some(id) = person["transporterId"].as_str() {
                people
                    .entry(id.to_owned())
                    .or_insert_with(|| person.clone());
            }
        }
        Self {
            summaries: summaries["itinerarySummaries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| Some((v["itineraryId"].as_str()?.to_owned(), v.clone())))
                .collect(),
            people,
        }
    }
    /// One itinerary's rows. Its stops and tasks, most of its response, are read straight into
    /// what shaping reads of them (`wire`), without a tree; that reading lives only while this
    /// runs.
    pub fn shape(&self, captured: &ItineraryCapture) -> Result<PreparedItinerary> {
        self.shape_text(captured, &captured.detail.text()?)
    }

    pub(super) fn shape_text(
        &self,
        captured: &ItineraryCapture,
        text: &str,
    ) -> Result<PreparedItinerary> {
        let invalid = || Error::new("routes_capture_invalid", 502);
        let response = wire::read(text).map_err(|_| invalid())?;
        let read = response.detail.0.ok_or_else(invalid)?;
        let detail = Value::Object(read.rest);
        let (stops, tasks, day) = stop_rows(
            read.stops.0.iter(),
            &detail["stopProgress"],
            &captured.transporter_id,
        );
        let inactive = inactive_rows(read.inactive.0.iter(), &tasks);
        drop((read.stops, read.inactive));
        let day = DayRow {
            removed: inactive.len() as i64,
            ..day
        };
        let (id, driver) = (&captured.id, &captured.transporter_id);
        Ok(PreparedItinerary {
            rows: self.rows(id, driver, &detail, &response.transporters, day),
            stops,
            tasks,
            inactive,
            unknown_stops: unknown_stop_rows(&detail),
            addresses: response.addresses.as_array().cloned().unwrap_or_default(),
        })
    }
    /// One itinerary's own rows as the day's list alone gives them.
    pub(super) fn listed(&self, id: &str, transporter_id: &str) -> ItineraryRows {
        let day = DayRow::listed(self.summary(id));
        self.rows(id, transporter_id, &Value::Null, &Value::Null, day)
    }
    /// One itinerary's own rows from its summary on the day's list, its response's `detail` and
    /// the drivers that names, null when only the list was read, and `day`, what either counted.
    fn rows(
        &self,
        id: &str,
        transporter_id: &str,
        detail: &Value,
        transporters: &Value,
        day: DayRow,
    ) -> ItineraryRows {
        let summary = self.summary(id);
        let person = self
            .people
            .get(transporter_id)
            .or_else(|| {
                transporters
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|t| t["transporterId"].as_str() == Some(transporter_id))
            })
            .cloned()
            .unwrap_or(Value::Null);
        let driver_name = match (text(&person["firstName"]), text(&person["lastName"])) {
            (Some(first), Some(last)) => format!("{first} {last}"),
            _ => text(&detail["transporterName"]).unwrap_or_else(|| transporter_id.to_owned()),
        };
        let flat = flatten(summary, detail, transporter_id, &driver_name);
        let work_phone = self.work_phone(transporter_id, transporters);
        ItineraryRows {
            id: id.to_owned(),
            transporter_id: transporter_id.to_owned(),
            columns: (flat.into_iter())
                .chain([("work_phone", opt(work_phone))])
                .map(|(c, v)| (c.to_owned(), v))
                .collect(),
            breaks: break_rows(summary, detail),
            day: DayRow {
                departed_at: departed(summary, detail)
                    .or_else(|| stamp(&summary["itineraryStartTime"]))
                    .or_else(|| stamp(&detail["itineraryStartTime"])),
                session_end_at: stamp(&summary["sessionEndTime"])
                    .or_else(|| stamp(&detail["sessionEndTime"])),
                route_code: text(&summary["routeCode"]).or_else(|| text(&detail["routeCode"])),
                breaks_secs: integer(&summary["totalBreaksDurationSecs"]),
                overtime_secs: integer(&summary["overtimeDurationSecs"])
                    .or_else(|| integer(&detail["overtimeDurationSecs"])),
                ..day
            },
            person,
        }
    }
    /// An itinerary's summary on the day's list, null when it lists none.
    fn summary(&self, id: &str) -> &Value {
        self.summaries.get(id).unwrap_or(&Value::Null)
    }
    /// The work phone `driver`'s records show with their itinerary, by its last ten digits: the
    /// day's list's record of them, else `own`'s, the drivers the itinerary's response names; none
    /// when neither shows one.
    pub(super) fn work_phone(&self, driver: &str, own: &Value) -> Option<String> {
        if let Some(phone) = self
            .people
            .get(driver)
            .and_then(|r| r["workPhoneNumber"].as_str())
            .and_then(digits)
        {
            return Some(phone);
        }
        own.as_array()?
            .iter()
            .find(|r| r["transporterId"].as_str() == Some(driver))
            .and_then(|r| r["workPhoneNumber"].as_str())
            .and_then(digits)
    }
}

/// Every itinerary shaped: what a reprocess, which rebuilds a stored day at once, needs.
pub fn prepare(capture: &Capture) -> Result<Vec<PreparedItinerary>> {
    // Reject the aggregate before parsing any itinerary into a larger JSON tree.
    capture.validate_response_budget()?;
    let shaper = Shaper::new(&capture.lists.summaries);
    capture
        .itineraries
        .iter()
        .map(|i| shaper.shape(i))
        .collect()
}

pub(super) fn opt<T: Into<Value>>(value: Option<T>) -> Value {
    value.map(Into::into).unwrap_or(Value::Null)
}
/// A list as JSON text, `[]` when absent.
pub(super) fn list_text(value: &Value) -> String {
    match value.as_array() {
        Some(items) => Value::Array(items.clone()).to_string(),
        None => "[]".into(),
    }
}
/// A list as JSON text, or nothing when absent or empty.
pub(super) fn json_list(value: &Value) -> Value {
    match value.as_array() {
        Some(items) if !items.is_empty() => json!(Value::Array(items.clone()).to_string()),
        _ => Value::Null,
    }
}

#[cfg(test)]
#[path = "../tests/backend/shaping.rs"]
mod tests;
