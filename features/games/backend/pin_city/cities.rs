//! The cities, where each is on the map, and the day's five, the same at every DSP.
use super::ROUNDS;
use dispatch_core::{
    Error, Result,
    db::{Store, n, s},
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// A place on the map, in tenths of the units it is drawn in.
pub(crate) type Spot = [i32; 2];
/// The map's own edges, across and down.
pub(crate) const MAP: [RangeInclusive<i32>; 2] = [80..=9680, 40..=6160];
/// The map's scale: how many of its tenths the Earth's radius takes, and that radius.
const RADIUS: f64 = 13_000.0;
const RADIUS_MILES: f64 = 3958.8;

/// A city as a day keeps it, so a change to the list never touches a day already played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct City {
    pub name: String,
    pub state: String,
    pub at: Spot,
    /// Whether another city of some size has its name, so asking for it needs its state.
    pub shared: bool,
}

pub(super) struct Puzzle {
    pub number: i64,
    pub cities: Vec<City>,
}

/// Where a place is on the map: Albers's equal-area projection of the lower 48, the one the
/// states in `frontend/frames/pin_city/states.json` are drawn in.
pub(super) fn place(latitude: f64, longitude: f64) -> Spot {
    let (south, north) = (29.5_f64.to_radians().sin(), 45.5_f64.to_radians().sin());
    let cone = f64::midpoint(south, north);
    let project = |latitude: f64, longitude: f64| {
        let far = (1.0 + south * north - 2.0 * cone * latitude.to_radians().sin()).sqrt() / cone;
        let (x, y) = (cone * (longitude + 96.0).to_radians()).sin_cos();
        [far * x, far * y]
    };
    // The middle of the map, and where that is drawn.
    let middle = project(38.7, -96.6);
    let [x, y] = project(latitude, longitude);
    [
        4875.0 + RADIUS * (x - middle[0]),
        3050.0 + RADIUS * (y - middle[1]),
    ]
    .map(|k| k.round() as i32)
}

pub(super) fn miles(from: Spot, to: Spot) -> u32 {
    let [x, y] = [0, 1].map(|k| f64::from(from[k] - to[k]));
    (x.hypot(y) * RADIUS_MILES / RADIUS).round() as u32
}

/// `cities.txt`, a city a line: its name, state, latitude and longitude, and `shared` when
/// another has its name.
pub(super) fn every() -> Vec<City> {
    include_str!("cities.txt")
        .lines()
        .map(|line| {
            let mut parts = line.split('|');
            let mut part = || parts.next().expect("a city's name, state and place");
            let (name, state) = (part().to_owned(), part().to_owned());
            let [latitude, longitude] = [part(), part()].map(|k| k.parse().expect("degrees"));
            City {
                name,
                state,
                at: place(latitude, longitude),
                shared: parts.next().is_some(),
            }
        })
        .collect()
}

/// The day's cities, chosen for its first opener among those asked for least, so none comes
/// back until every other has been.
pub(super) fn puzzle(db: &Store, day: &str) -> Result<Puzzle> {
    let read = || {
        db.platform.one(
            "SELECT number, cities FROM games_pin_city_days WHERE day=?",
            [day],
        )
    };
    let row = match read()? {
        Some(row) => row,
        None => {
            // Chosen inside the insert: first visits at once agree on one day's cities.
            db.platform.exec(
                "INSERT OR IGNORE INTO games_pin_city_days(day,cities)
                 SELECT ?1, json_group_array(json(city)) FROM (
                   SELECT pool.value AS city FROM json_each(?2) pool LEFT JOIN (
                     SELECT city.value->>'name' AS name, city.value->>'state' AS state
                     FROM games_pin_city_days, json_each(cities) city
                   ) used ON used.name=pool.value->>'name' AND used.state=pool.value->>'state'
                   GROUP BY pool.key ORDER BY count(used.name), random() LIMIT ?3)",
                params![day, serde_json::to_string(&every())?, ROUNDS as i64],
            )?;
            read()?.ok_or_else(|| Error::new("pin_city_missing", 500))?
        }
    };
    Ok(Puzzle {
        number: n(&row, "number"),
        cities: serde_json::from_str(s(&row, "cities"))?,
    })
}
