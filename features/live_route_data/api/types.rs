//! Only what the dispatcher's map shows. Times are epoch milliseconds.
use serde::Serialize;

/// Active private labels for this map edition. Bounds are inclusive zoom-14 tile indexes.
#[derive(serde::Deserialize, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
pub struct MapOverlay {
    pub base: String,
    pub edition: String,
    pub version: String,
    pub bounds: Vec<u32>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveRoutes {
    /// Shared only by polls with continuous assignments and unexpired map data.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub map_scope: Option<String>,
    pub cursor: String,
    pub drivers: Vec<LiveDriver>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub updated_at: Option<i64>,
    pub interval_seconds: u32,
    pub timezone: String,
    pub fixture: bool,
    pub house_numbers_version: Option<String>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveRoutePace {
    pub route: Option<String>,
    pub pace: Option<String>,
    pub delta: Option<i32>,
    /// Only place the plan on the driver's bar when the stop counts agree.
    pub planned: Option<i32>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveDriver {
    pub id: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub assignment_at: i64,
    pub name: String,
    #[serde(flatten)]
    #[cfg_attr(feature = "ts", ts(flatten))]
    pub primary: LiveRoutePace,
    pub assists: Vec<LiveRoutePace>,
    pub van: Option<String>,
    pub phone: Option<String>,
    pub position: Option<LivePoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_known: Option<LivePoint>,
    pub completed: i32,
    pub total: i32,
    pub packages: i32,
    pub delivered: i32,
    pub remaining: i32,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub position_at: Option<i64>,
    pub issues: i32,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub finish_at: Option<i64>,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LivePoint {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveRouteDetail {
    pub cursor: String,
    pub id: String,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub updated_at: Option<i64>,
    pub stops: Vec<LiveStop>,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveStop {
    pub id: String,
    pub number: i32,
    pub address: Option<String>,
    pub position: Option<LivePoint>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub planned_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expected_at: Option<i64>,
    pub packages: Vec<LiveParcel>,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveParcel {
    pub id: String,
    pub tracking: Option<String>,
    pub address_id: Option<String>,
    pub address: Option<String>,
    pub planned_position: Option<LivePoint>,
    pub driver_aid: Option<String>,
    pub tote: Option<String>,
    pub notes: Vec<String>,
    pub access_codes: Vec<String>,
    pub animal: bool,
    pub details_loaded: bool,
    pub status: &'static str,
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exception: Option<LiveIssueKind>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub start_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub end_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub executed_at: Option<i64>,
    pub position: Option<LivePoint>,
    pub task: Option<String>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveStopDetails {
    pub stop_id: String,
    pub parcels: Vec<LiveParcelDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub retry_after_ms: Option<u32>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveParcelDetails {
    pub id: String,
    pub tote: Option<String>,
    pub notes: Vec<String>,
    pub access_codes: Vec<String>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveUpdates {
    pub cursor: String,
    pub fleet: Option<LiveRoutes>,
    pub positions: Vec<LivePosition>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LivePosition {
    pub id: String,
    pub position: Option<LivePoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_known: Option<LivePoint>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub position_at: Option<i64>,
}

/// A per-roster map projection. Counts cover only the routes already read.
#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveOverview {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated_at: i64,
    pub cursor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
    pub loaded: usize,
    pub left: usize,
    pub completed: usize,
    pub issues: usize,
    pub package_issues: usize,
    pub refreshing: bool,
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<LiveMapRoute>>"))]
    pub routes: Option<Vec<std::sync::Arc<super::rows::MapRow>>>,
    /// State changes only. Each route and indexed stop must match the exact base.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "ts",
        ts(
            optional,
            type = "[string, number, [number, string, 'left' | 'completed' | 'issue'][]][]"
        )
    )]
    pub edits: Option<Vec<std::sync::Arc<super::rows::Edits>>>,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveMapRoute {
    pub id: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub assignment_at: i64,
    pub stops: Vec<LiveMapStop>,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
pub struct LiveMapStop {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pickup: Option<bool>,
    pub id: String,
    pub number: i32,
    pub address: Option<String>,
    pub position: Option<LivePoint>,
    #[cfg_attr(feature = "ts", ts(type = "'left' | 'completed' | 'issue'"))]
    pub state: &'static str,
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exceptions: Option<Vec<LivePackageIssue>>,
}

#[derive(Clone, Copy, Serialize, PartialEq, Debug)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub enum LiveIssueKind {
    Missing,
    Reattemptable,
    Undeliverable,
    Returned,
    PickupFailed,
    Other,
}

#[derive(Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
pub struct LivePackageIssue {
    pub kind: LiveIssueKind,
    pub tracking: Option<String>,
    pub reason: Option<String>,
}

/// Only applies to the exact previous version and stop order. ETA-only
/// updates need no addresses, parcel data or geometry.
#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveRoutePatch {
    pub id: String,
    pub base: String,
    pub cursor: String,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub updated_at: Option<i64>,
    pub count: usize,
    pub changes: Vec<(usize, LiveStop)>,
    #[cfg_attr(feature = "ts", ts(type = "[number, number | null][]"))]
    pub estimates: Vec<(usize, Option<i64>)>,
}

/// Small, non-identifying facts from the same read as a fleet marker.
#[derive(Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveStopSummary {
    pub count: usize,
    pub locations: usize,
    pub animal: bool,
    pub feet: Option<f64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub planned_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expected_at: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub executed_at: Option<i64>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LivePopupParcel {
    pub tracking: Option<String>,
    pub driver_aid: Option<String>,
    pub status: &'static str,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub tote: Option<String>,
    pub notes: Vec<String>,
    pub access_codes: Vec<String>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts",
    ts(export_to = "features/live_route_data/api/generated/")
)]
#[serde(rename_all = "camelCase")]
pub struct LiveStopPopup {
    pub id: String,
    pub number: i32,
    pub state: &'static str,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated_at: i64,
    pub summary: LiveStopSummary,
    pub packages: Vec<LivePopupParcel>,
}
