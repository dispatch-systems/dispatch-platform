//! What is read of a day's routes on Cortex, each kept as Amazon sent it: its two lists, the
//! itineraries page's and the newer routes page's, which a live read keeps alone, and every
//! itinerary they name, which a collection keeps with them.
use crate::discovery::{CollectionRequest, Discovery, Scope};
use base64::{Engine, engine::general_purpose::STANDARD};
use dispatch_core::{Error, Result, db::now, ensure, text_enum};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Read;

pub const JOB_KIND: &str = "cortex.routes.collect";
/// Itineraries a day may list, well above any station seen.
pub const MAX_ITINERARIES: usize = 1000;
/// Stops and tasks one itinerary may hold.
pub const MAX_STOPS: usize = 5000;
pub const MAX_TASKS: usize = 20_000;
/// As much as one response may be. The largest itinerary seen was 1.4 MB.
pub const MAX_BODY: usize = 32 * 1024 * 1024;
/// Uncompressed provider responses retained for one day. A day of 83 itineraries held 125 MB;
/// this bounds their combined parse, compression and storage amplification.
pub const MAX_CAPTURE_BYTES: usize = 512 * 1024 * 1024;
/// New route archives favor a fast write. The framing and reader are the same at every level.
const ARCHIVE_LEVEL: i32 = 1;

/// Adds one response to a day's total without allowing overflow or a partial capture.
pub(super) fn add_capture_bytes(total: usize, additional: usize) -> Result<usize> {
    let next = total
        .checked_add(additional)
        .filter(|next| *next <= MAX_CAPTURE_BYTES);
    next.ok_or_else(|| Error::new("routes_source_too_large", 502))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Collection {
    #[serde(rename = "routes")]
    Routes,
}
text_enum! {
    /// How a day is read: a completed day once, or today as it stands.
    #[derive(Default)]
    pub enum Mode {
        #[default]
        Final => "final",
        Snapshot => "snapshot",
    }
}
/// One day of one station's routes, as a job asks for it. The station, names and
/// timezone let the driver find the service area and provider on Cortex, as the meal
/// collection does; a resolved scope is carried once known.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub collection: Collection,
    #[serde(default)]
    pub mode: Mode,
    pub date: String,
    pub station: String,
    pub timezone: String,
    pub dsp_name: String,
    pub dsp_abbreviation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_area_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}
impl Request {
    /// Whether a job request or a collection names the routes collection.
    pub fn is(value: &Value) -> bool {
        value.get("collection") == Some(&json!("routes"))
    }
    pub fn parse(value: &Value) -> Result<Option<Self>> {
        Self::is(value).then(|| Self::read(value)).transpose()
    }
    /// The routes request `value` is.
    pub(crate) fn read(value: &Value) -> Result<Self> {
        let request: Self = dispatch_core::foundation::wire::request(value)?;
        request.validate()?;
        Ok(request)
    }
    pub fn validate(&self) -> Result<()> {
        self.discovery().scope("discovery", "discovery")?;
        if let (Some(area), Some(provider)) = (&self.service_area_id, &self.provider) {
            self.discovery().scope(area, provider)?;
        } else {
            ensure(
                self.service_area_id.is_none() && self.provider.is_none(),
                "invalid_input",
                400,
            )?;
        }
        Ok(())
    }
    fn discovery(&self) -> Discovery {
        Discovery {
            date: self.date.clone(),
            station: self.station.clone(),
            timezone: self.timezone.clone(),
            dsp_name: self.dsp_name.clone(),
            dsp_abbreviation: self.dsp_abbreviation.clone(),
        }
    }
    /// What the driver resolves the scope from: the scope itself when known.
    pub fn scope_request(&self) -> CollectionRequest {
        match (&self.service_area_id, &self.provider) {
            (Some(area), Some(provider)) => CollectionRequest::Scoped(Scope {
                date: self.date.clone(),
                station: self.station.clone(),
                service_area_id: area.clone(),
                provider: provider.clone(),
                timezone: self.timezone.clone(),
            }),
            _ => CollectionRequest::Discover(self.discovery()),
        }
    }
}

/// One driver's itinerary as the detail API answered.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItineraryCapture {
    pub id: String,
    pub transporter_id: String,
    pub detail: Compressed,
}
text_enum! {
    /// How a response is compressed.
    pub enum Encoding {
        /// As Amazon sends one.
        Gzip => "gzip",
        /// As one is packed here, smaller.
        Zstd => "zstd",
    }
}
/// A response's JSON text, kept compressed, as Amazon sent it or as it is stored (`packed`): a
/// day's are tens of megabytes as text and a few compressed, so each is text only while something
/// reads it. Outside this process it is its text; a job carries it to its keeper compressed
/// (`Capture::carried`), and it reads from either.
#[derive(Clone, Debug)]
pub struct Compressed {
    pub encoding: Encoding,
    pub body: Vec<u8>,
    /// How long its text is.
    pub bytes: usize,
}
impl Compressed {
    /// `text`, packed here, no longer than a response may be (`MAX_BODY`).
    pub fn of_text(text: &str) -> Result<Self> {
        Self::compress(text, ARCHIVE_LEVEL)
    }
    /// Non-archived reads (the live map and meal evidence) keep their own packing.
    pub(super) fn temporary(text: &str) -> Result<Self> {
        Self::compress(text, 9)
    }
    fn compress(text: &str, level: i32) -> Result<Self> {
        ensure(text.len() <= MAX_BODY, "routes_source_too_large", 502)?;
        Ok(Self {
            encoding: Encoding::Zstd,
            body: zstd::bulk::compress(text.as_bytes(), level)?,
            bytes: text.len(),
        })
    }
    /// It as it is stored: one kept as Amazon sent it, packed here.
    pub fn packed(self) -> Result<Self> {
        match self.encoding {
            Encoding::Gzip => Self::of_text(&self.text()?),
            Encoding::Zstd => Ok(self),
        }
    }
    /// Its text, as long as it says it is, and no longer than a response may be (`MAX_BODY`). One
    /// that does not decompress fails as any stored response that does not (`operation_failed`).
    pub fn text(&self) -> Result<String> {
        ensure(self.bytes <= MAX_BODY, "routes_source_too_large", 502)?;
        let (body, most) = (&*self.body, self.bytes as u64 + 1);
        let mut text = Vec::new();
        match self.encoding {
            Encoding::Gzip => GzDecoder::new(body).take(most).read_to_end(&mut text)?,
            Encoding::Zstd => (zstd::Decoder::new(body)?.take(most)).read_to_end(&mut text)?,
        };
        ensure(text.len() == self.bytes, "routes_capture_invalid", 502)?;
        String::from_utf8(text).map_err(|_| Error::new("routes_capture_invalid", 502))
    }
}
impl Serialize for Compressed {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let text = self.text().map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&text)
    }
}
impl<'de> Deserialize<'de> for Compressed {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Read {
            Text(String),
            Carried(Carried),
        }
        match Read::deserialize(deserializer)? {
            Read::Text(text) => Self::of_text(&text).map_err(serde::de::Error::custom),
            Read::Carried(carried) => Ok(Self {
                encoding: carried.encoding,
                body: (STANDARD.decode(carried.body)).map_err(serde::de::Error::custom)?,
                bytes: carried.bytes,
            }),
        }
    }
}
/// A response as a job carries it: compressed as it is held, in base64, and how long its
/// text is.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Carried {
    encoding: Encoding,
    body: String,
    bytes: usize,
}
/// A day's two lists: the itineraries page's, which names every itinerary with its driver and
/// how far along it is, and the newer routes page's.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lists {
    pub scope: Scope,
    /// When the read they came in began, and ended.
    pub started_at: i64,
    pub finished_at: i64,
    pub summaries: Value,
    pub route_summaries: Value,
}
impl Lists {
    /// `scope`'s, as a read that began at `started_at` has them now.
    pub(super) fn of(
        scope: &Scope,
        started_at: i64,
        summaries: Value,
        route_summaries: Value,
    ) -> Self {
        Self {
            scope: scope.clone(),
            started_at,
            finished_at: now().max(started_at),
            summaries,
            route_summaries,
        }
    }
    /// That they are the lists of the day `request` names, each of them one.
    pub fn validate(&self, request: &Request) -> Result<()> {
        request.validate()?;
        self.scope.validate()?;
        ensure(
            self.scope.date == request.date && self.scope.station == request.station,
            "routes_scope_mismatch",
            502,
        )?;
        ensure(
            self.started_at > 0
                && self.finished_at >= self.started_at
                && self.summaries["itinerarySummaries"].is_array()
                && self.route_summaries["rmsRouteSummaries"].is_array(),
            "routes_capture_invalid",
            502,
        )?;
        itineraries_listed(&self.summaries, &self.scope).map(|_| ())
    }
}
/// A day's routes as collected, before they are stored: its lists, and every itinerary they
/// name for the scope.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Capture {
    pub version: u32,
    pub collection: Collection,
    pub mode: Mode,
    pub lists: Lists,
    pub itineraries: Vec<ItineraryCapture>,
}
impl Capture {
    /// The day of `lists`, whose read ends now, with the last of its `itineraries`.
    pub(super) fn of(mode: Mode, mut lists: Lists, itineraries: Vec<ItineraryCapture>) -> Self {
        lists.finished_at = now().max(lists.finished_at);
        Self {
            version: 1,
            collection: Collection::Routes,
            mode,
            lists,
            itineraries,
        }
    }
    /// The capture as a job carries it to its keeper, within this process: as it serializes,
    /// but with each itinerary's response compressed as it is held, never inflated to its text
    /// only to be compressed again where it's read.
    pub fn carried(self) -> Result<Value> {
        let details: Vec<Value> = self
            .itineraries
            .iter()
            .map(|itinerary| {
                let detail = &itinerary.detail;
                serde_json::to_value(Carried {
                    encoding: detail.encoding,
                    body: STANDARD.encode(&detail.body),
                    bytes: detail.bytes,
                })
            })
            .collect::<std::result::Result<_, _>>()?;
        // Everything else as it serializes, each response left out for the one above.
        let none = Compressed::of_text("")?;
        let listed = Self {
            itineraries: self
                .itineraries
                .into_iter()
                .map(|itinerary| ItineraryCapture {
                    detail: none.clone(),
                    ..itinerary
                })
                .collect(),
            ..self
        };
        let mut carried = serde_json::to_value(listed)?;
        for (itinerary, detail) in carried["itineraries"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .zip(details)
        {
            itinerary["detail"] = detail;
        }
        Ok(carried)
    }
}
/// Only what validation reads of an itinerary: whose it is and how many stops and
/// tasks it has, without building the rest of its tree.
#[derive(Deserialize)]
pub(super) struct Outline {
    #[serde(rename = "itineraryDetails")]
    details: OutlineDetails,
}
#[derive(Deserialize)]
struct OutlineDetails<Id = Value, Field = Value, Stops = Vec<OutlineStop>> {
    #[serde(rename = "itineraryId")]
    itinerary: Id,
    #[serde(rename = "transporterId")]
    transporter: Id,
    #[serde(default, rename = "companyId")]
    provider: Field,
    #[serde(default, rename = "serviceAreaId")]
    area: Field,
    #[serde(default, rename = "localDate")]
    date: Field,
    stops: Option<Stops>,
}
#[derive(Deserialize)]
struct OutlineStop {
    tasks: Option<Vec<serde::de::IgnoredAny>>,
}

/// Native reads validate several itineraries at once. Keep only the current
/// stop. Its ignored tasks are zero-sized, so counting them allocates no buffer.
struct CheckedStops;
impl<'de> Deserialize<'de> for CheckedStops {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        struct Stops;
        impl<'de> serde::de::Visitor<'de> for Stops {
            type Value = CheckedStops;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an array of stops")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<CheckedStops, A::Error> {
                let mut stops = 0;
                let mut tasks = 0;
                while let Some(stop) = seq.next_element::<OutlineStop>()? {
                    stops += 1;
                    tasks += stop.tasks.map_or(0, |items| items.len());
                    if stops > MAX_STOPS || tasks > MAX_TASKS {
                        return Err(serde::de::Error::custom("itinerary exceeds its limits"));
                    }
                }
                Ok(CheckedStops)
            }
        }
        de.deserialize_seq(Stops)
    }
}

/// Serde also reads a struct from an array in field order. The archive reader needs
/// named fields, so require objects for the native response and its itineraryDetails.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        struct Fields<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Fields<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        de.deserialize_map(Fields(std::marker::PhantomData))
    }
}
impl Outline {
    /// Check a native response before accepting it into the day's archive.
    pub(super) fn for_archive(text: &str, id: &str, transporter: &str) -> bool {
        #[derive(Deserialize)]
        struct Archive {
            #[serde(rename = "itineraryDetails")]
            details: Object<OutlineDetails<String, serde::de::IgnoredAny, CheckedStops>>,
        }
        serde_json::from_str::<Object<Archive>>(text).is_ok_and(|Object(read)| {
            let Object(details) = read.details;
            details.itinerary == id && details.transporter == transporter
        })
    }
    /// A route file always belongs to the listed pair. A single route read outside
    /// a collection must also agree with the live list wherever it names its scope.
    pub(super) fn check(
        text: &str,
        id: &str,
        transporter: &str,
        scope: Option<&Scope>,
    ) -> Result<()> {
        let read: Self =
            serde_json::from_str(text).map_err(|_| Error::new("routes_capture_invalid", 502))?;
        read.details.validate(id, transporter, scope)
    }
}
impl OutlineDetails {
    fn validate(self, id: &str, transporter: &str, scope: Option<&Scope>) -> Result<()> {
        let stops = self.stops.unwrap_or_default();
        ensure(
            self.itinerary == id && self.transporter == transporter && stops.len() <= MAX_STOPS,
            "routes_scope_mismatch",
            502,
        )?;
        if let Some(scope) = scope {
            let day = dispatch_core::foundation::clock::date(&scope.date)?;
            ensure(
                (self.provider.is_null() || self.provider == scope.provider)
                    && (self.area.is_null() || self.area == scope.service_area_id)
                    && (self.date.is_null()
                        || self.date == scope.date
                        || self.date == json!([day.year(), day.month(), day.day()])),
                "routes_scope_mismatch",
                502,
            )?;
        }
        let tasks: usize = stops
            .iter()
            .map(|stop| stop.tasks.as_ref().map_or(0, Vec::len))
            .sum();
        ensure(tasks <= MAX_TASKS, "routes_source_too_large", 502)
    }
}

/// An identifier as the API spells them.
pub fn token(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:#".contains(&b))
}
/// The list's summaries this scope covers: every driver's, or the provider's own.
pub fn listed(summaries: &Value, scope: &Scope) -> Vec<(String, String)> {
    summaries["itinerarySummaries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|summary| {
            scope.provider == "ALL_DRIVERS" || summary["companyId"] == json!(scope.provider)
        })
        .filter_map(|summary| {
            Some((
                summary["itineraryId"].as_str()?.to_owned(),
                summary["transporterId"].as_str()?.to_owned(),
            ))
        })
        .collect()
}
/// The itineraries `listed` finds, each with an identifier a request can be made for, and no
/// more of them than a day may have: every read asks by these.
pub(super) fn itineraries_listed(
    summaries: &Value,
    scope: &Scope,
) -> Result<Vec<(String, String)>> {
    let listed = listed(summaries, scope);
    ensure(
        listed.len() <= MAX_ITINERARIES,
        "routes_source_too_large",
        502,
    )?;
    ensure(
        listed
            .iter()
            .all(|(id, transporter)| token(id, 128) && token(transporter, 64)),
        "routes_scope_mismatch",
        502,
    )?;
    Ok(listed)
}
impl Capture {
    /// The total uncompressed provider data this capture holds.
    pub fn validate_response_budget(&self) -> Result<()> {
        let lists = &self.lists;
        let mut total = add_capture_bytes(0, serde_json::to_vec(&lists.summaries)?.len())?;
        total = add_capture_bytes(total, serde_json::to_vec(&lists.route_summaries)?.len())?;
        for itinerary in &self.itineraries {
            total = add_capture_bytes(total, itinerary.detail.bytes)?;
        }
        Ok(())
    }
    /// The capture, once `validate` passes it against `request`, checked away from the threads
    /// serving requests: the checks inflate and read every itinerary.
    pub async fn checked(self, request: &Request) -> Result<Self> {
        self.checked_with(request, Self::validate).await
    }
    /// Only a fresh native day has already checked each outline as the response arrived.
    pub(super) async fn checked_native(self, request: &Request) -> Result<Self> {
        self.checked_with(request, Self::validate_day).await
    }
    async fn checked_with(
        self,
        request: &Request,
        validate: fn(&Self, &Request) -> Result<()>,
    ) -> Result<Self> {
        let request = request.clone();
        tokio::task::spawn_blocking(move || validate(&self, &request).map(|()| self))
            .await
            .map_err(|_| Error::new("routes_capture_invalid", 502))?
    }
    /// That it is the day `request` names, read as it asks, and whole: every itinerary its lists
    /// name, each its driver's.
    pub fn validate(&self, request: &Request) -> Result<()> {
        self.validate_day(request)?;
        for captured in &self.itineraries {
            Outline::check(
                &captured.detail.text()?,
                &captured.id,
                &captured.transporter_id,
                None,
            )?;
        }
        Ok(())
    }
    /// Check the request, aggregate budget and ordered membership independently of the bodies.
    fn validate_day(&self, request: &Request) -> Result<()> {
        ensure(self.version == 1, "routes_capture_invalid", 502)?;
        self.lists.validate(request)?;
        ensure(self.mode == request.mode, "routes_scope_mismatch", 502)?;
        self.validate_response_budget()?;
        let listed = itineraries_listed(&self.lists.summaries, &self.lists.scope)?;
        ensure(
            self.itineraries.len() == listed.len(),
            "routes_capture_invalid",
            502,
        )?;
        for (captured, (id, transporter)) in self.itineraries.iter().zip(&listed) {
            ensure(
                captured.id == *id && captured.transporter_id == *transporter,
                "routes_scope_mismatch",
                502,
            )?;
        }
        Ok(())
    }
}

/// What fixture mode collects: a small, complete day with two drivers, each out on a work phone of
/// their own, so a live read of it settles a hold on each.
pub fn fixture(request: &Request) -> Result<Capture> {
    fixture_in(request, &fixture_scope(request))
}
/// Where fixture mode reads `request`: the service area and provider it names, or the
/// fixture's own.
pub(super) fn fixture_scope(request: &Request) -> Scope {
    Scope {
        date: request.date.clone(),
        station: request.station.clone(),
        service_area_id: request
            .service_area_id
            .clone()
            .unwrap_or_else(|| "area-demo".into()),
        provider: request
            .provider
            .clone()
            .unwrap_or_else(|| "provider-demo".into()),
        timezone: request.timezone.clone(),
    }
}
/// Fixture mode's day for `request`, read in `scope`.
pub(super) fn fixture_in(request: &Request, scope: &Scope) -> Result<Capture> {
    request.validate()?;
    let started_at = now();
    let day = dispatch_core::foundation::clock::date(&request.date)?;
    let midnight = dispatch_core::foundation::clock::utc(day.at(8, 0, 0, 0));
    let hour = 3_600_000;
    let drivers = [
        ("driver-1", "Fixture", "Driver", "CX101", "12065550190"),
        ("driver-2", "Second", "Driver", "CX102", "12065550191"),
    ];
    let summaries: Vec<Value> = drivers
        .iter()
        .enumerate()
        .map(|(i, (transporter, _, _, route, _))| {
            json!({"itineraryId":format!("itinerary-{}", i + 1),"transporterId":transporter,
                "companyId":scope.provider,"routeCode":route,"routeCodes":[route],"vinNumber":"1FTFIXTURE00000",
                "executionStatus":"COMPLETE","progressStatus":"ON_TIME","serviceTypeName":"Standard Parcel",
                "plannedDepartureTime":midnight,"itineraryStartTime":midnight + 10 * 60_000,
                "transporterTimeAttributes":{"actualDepartureTime":midnight + 15 * 60_000,"plannedDepartureTime":midnight},
                "waveStartTime":midnight - 20 * 60_000,"sessionEndTime":midnight + 8 * hour,
                "projectedCompletionTime":midnight + 8 * hour,"lastStopExecutionTime":midnight + 3 * hour,
                "lastDriverEventTime":midnight + 7 * hour,
                "blockDurationInMinutes":600,"totalLocations":2,"completedLocations":2,"totalPackages":2,
                "packageSummary":{"DELIVERED":2 - i as i64,"REMAINING":0,"UNDELIVERABLE":i as i64},
                "stopsImpacted":0,"packagesImpacted":i as i64,"totalBreaksDurationSecs":1800,"overtimeDurationSecs":0,
                "stopCompletionRate":1.0,"stopProgress":{"completed":2,"total":2},
                "breaks":[{"breakId":"break-1","punchId":"punch-1","sequenceNumber":1,"state":"OFF","type":"MEAL",
                    "timeStampOn":midnight + 4 * hour,"timeStampOff":midnight + 4 * hour + 1_800_000}],
                "plannedBreaks":[{"breakId":"planned-1","type":"MEAL","plannedStart":midnight + 4 * hour,
                    "plannedEnd":midnight + 4 * hour + 1_800_000}]})
        })
        .collect();
    let transporters: Vec<Value> = drivers
        .iter()
        .map(|(transporter, first, last, _, phone)| {
            json!({"transporterId":transporter,"firstName":first,"lastName":last,"initials":"FD",
                "workPhoneNumber":phone,"personType":["DELIVERY_ASSOCIATE"],"lastLocation":null})
        })
        .collect();
    let companies = json!([{"companyId":scope.provider,"companyName":"Fixture Logistics","companyShortCode":"FXTR","id":scope.provider}]);
    let summaries = json!({"itinerarySummaries":summaries,"transporters":transporters,"companies":companies,
        "transporterPackageSummaries":[],"workHourAnomalies":[],"backendTime":started_at});
    let route_summaries = json!({"rmsRouteSummaries":drivers.iter().enumerate().map(|(i, (transporter, _, _, route, _))| {
            json!({"routeId":format!("{}", 1000 + i),"rmsRouteId":format!("rms-{}", i + 1),"routeCode":route,
                "serviceAreaId":scope.service_area_id,"companyId":scope.provider,"serviceTypeName":"Standard Parcel",
                "routeStatus":"COMPLETE","progressStatus":"ON_TIME","plannedDepartureTime":midnight,
                "routeCreationTime":midnight - 6 * hour,"routeDuration":28800,"totalStops":2,"totalTasks":2,
                "unassignedStops":0,"unassignedPackages":0,"lateDeparting":false,"preDispatch":false,"sameDayRoute":false,
                "transporters":[{"transporterId":transporter,"itineraryId":format!("itinerary-{}", i + 1)}]})
        }).collect::<Vec<_>>(),"transporters":transporters,"companies":companies,"transporterPackageSummaries":[],
        "workHourAnomalies":[],"backendTime":started_at});
    let addresses: Vec<Value> = (1..=2)
        .map(|n| {
            json!({"addressId":format!("address-{n}"),"address1":format!("{n}00 Example St"),"address2":null,"address3":null,
                "city":"Fixture","state":"CA","postalCode":"90000",
                "geocode":{"latitude":34.0 + n as f64 / 100.0,"longitude":-118.0,"scope":0}})
        })
        .collect();
    let task = |index: usize, kind: &str, state: &str, address: &str, when: i64, tracking: &str| {
        json!({"taskId":format!("task-{index}"),"transporterId":null,"referenceId":format!("ref-{index}"),
            "taskType":kind,"taskState":state,"taskStateContext":if state == "DELIVERED" {"DELIVERED_TO_DOORSTEP"} else {"NONE"},
            "executionStatus":"COMPLETE","addressId":address,"promiseType":"STANDARD",
            "windowStartTime":midnight,"windowEndTime":midnight + 12 * hour,"actualExecutionTime":when,
            "executionGeocode":{"latitude":34.01,"longitude":-118.0,"scope":0},
            "recentTaskEvents":[{"taskState":state,"taskStateContext":"NONE","executionTime":when}],
            "length":"10.0","width":"5.0","height":"4.0","weight":"2.5","volumeUnit":"IN","weightUnit":"LB",
            "boxType":"SMALL_ENVELOPE","timeWindowed":false,"highValueTaskFlag":false,"customerReturn":false,
            "addressTypeInfo":"RESIDENTIAL",
            "domainMap":{"scannableId":tracking,"orderId":format!("order-{index}"),"trId":format!("ref-{index}"),"SOURCE":"AMAZON"}})
    };
    let itineraries = drivers
        .iter()
        .enumerate()
        .map(|(i, (transporter, _, _, route, _))| {
            let id = format!("itinerary-{}", i + 1);
            let base = 10 * i;
            let stops = json!([
                {"stopId":format!("stop-{}-1", i + 1),"sequenceNumber":1,"addressId":"station","itineraryStopType":"PICK_UP",
                 "routeCode":route,"plannedStartTime":midnight,"plannedEndTime":midnight + 600_000,
                 "expectedStartTime":midnight,"actualStartTime":null,
                 "dispatchStopFlag":true,
                 "tasks":[task(base + 1, "PICK_UP", "PICKED_UP", "station", midnight, "TBA000000000001"),
                          task(base + 2, "PICK_UP", "PICKED_UP", "station", midnight, "TBA000000000002")]},
                {"stopId":format!("stop-{}-2", i + 1),"sequenceNumber":2,"addressId":"address-1","itineraryStopType":"DROP_OFF",
                 "routeCode":route,"plannedStartTime":midnight + 2 * hour,"plannedEndTime":midnight + 2 * hour + 600_000,
                 "expectedStartTime":midnight + 2 * hour,"actualStartTime":null,
                 "highValueStopFlag":false,
                 "tasks":[task(base + 3, "DROP_OFF", "DELIVERED", "address-1", midnight + 2 * hour, "TBA000000000001"),
                          task(base + 4, "DROP_OFF", if i == 0 {"DELIVERED"} else {"UNDELIVERABLE"},
                               "address-2", midnight + 3 * hour, "TBA000000000002")]}
            ]);
            ItineraryCapture {
                id: id.clone(),
                transporter_id: (*transporter).into(),
                detail: Compressed::of_text(
                    &json!({"itineraryDetails":{"itineraryId":id,"transporterId":transporter,"transporterName":"Fixture Driver",
                    "serviceAreaId":scope.service_area_id,"companyId":scope.provider,"localDate":[day.year(),day.month(),day.day()],"routeCode":route,
                    "executionStatus":"COMPLETE","progressStatus":"ON_TIME","itineraryStartTime":midnight + 10 * 60_000,
                    "plannedDepartureTime":midnight,"sessionEndTime":midnight + 8 * hour,"routeCreationTime":midnight - 6 * hour,
                    "routeDuration":28800,"itineraryDuration":28200,"stopProgress":{"completed":2,"total":2},
                    "transporterTimeAttributes":{"actualDepartureTime":midnight + 15 * 60_000,"plannedDepartureTime":midnight},
                    "breaks":[],"plannedBreaks":[],
                    "inactiveTasks":[task(base + 9, "DROP_OFF", "INACTIVE", "address-2", midnight + hour, "TBA000000000009")],
                    "unknownStops":[{"enterTime":midnight + 5 * hour,"exitTime":midnight + 5 * hour + 600_000,
                        "enterLatitude":34.02,"enterLongitude":-118.01,"exitLatitude":34.02,"exitLongitude":-118.01}],
                    "rescueActions":[{"type":"RESCUED","transporterId":"driver-9"}],
                    "stops":stops,"weatherData":null},
                    "addresses":addresses,"transporters":[transporters[i].clone()],"companies":companies,
                    "itineraryPartners":null,"routePauseStatus":null})
                .to_string(),
                )
                .expect("a fixture itinerary compresses"),
            }
        })
        .collect();
    let lists = Lists::of(scope, started_at, summaries, route_summaries);
    let capture = Capture::of(request.mode, lists, itineraries);
    capture.validate(request)?;
    Ok(capture)
}
