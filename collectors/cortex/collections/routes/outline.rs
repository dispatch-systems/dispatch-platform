//! Structural validation of Cortex itinerary responses before publication.
use super::capture::{MAX_STOPS, MAX_TASKS};
use crate::discovery::Scope;
use dispatch_core::{Error, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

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

/// Validate even unused scope fields with the archive reader's JSON depth,
/// string and number checks. IgnoredAny skips those checks, while Value would
/// build a tree for every itinerary being downloaded at once.
#[derive(Default)]
struct CheckedField;
impl<'de> Deserialize<'de> for CheckedField {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        de.deserialize_any(Self)
    }
}
impl<'de> serde::de::Visitor<'de> for CheckedField {
    type Value = Self;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        self,
        mut seq: A,
    ) -> std::result::Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_map<M: serde::de::MapAccess<'de>>(
        self,
        mut map: M,
    ) -> std::result::Result<Self, M::Error> {
        // With raw_value enabled, serde_json::Value treats this first key as
        // embedded JSON. Apply the same check before the retry opportunity ends.
        let Some(first) = map.next_key::<String>()? else {
            return Ok(self);
        };
        if first == "$serde_json::private::RawValue" {
            let embedded = map.next_value::<String>()?;
            // RawValue requires the exact value. from_str alone allows padding.
            if embedded.trim_ascii().len() != embedded.len() {
                return Err(serde::de::Error::custom("padding around embedded JSON"));
            }
            return serde_json::from_str(&embedded).map_err(serde::de::Error::custom);
        }
        map.next_value::<Self>()?;
        while map.next_entry::<Self, Self>()?.is_some() {}
        Ok(self)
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
            details: Object<OutlineDetails<String, CheckedField, CheckedStops>>,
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
