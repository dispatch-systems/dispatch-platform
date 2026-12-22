use super::*;
use crate::backend::fixture::ready;
use cities::{MAP, every, place};
use dispatch_core::testing;
use std::collections::HashSet;

/// d3's `geoAlbersUsa`, which drew the states, puts these cities here.
#[test]
fn a_city_is_where_the_map_that_drew_the_states_puts_it() {
    for (latitude, longitude, spot) in [
        (47.6062, -122.3321, [976, 463]),
        (25.7741, -80.1936, [8227, 5723]),
        (43.6135, -116.2035, [1701, 1577]),
        (31.7587, -106.4869, [2970, 4527]),
        (42.3584, -71.0598, [9087, 1671]),
    ] {
        assert_eq!(place(latitude, longitude), spot);
    }
}

#[test]
fn a_pin_scores_by_how_many_miles_it_is_from_the_city() {
    for (away, points) in [
        (0, 100),
        (25, 100),
        (27, 100),
        (28, 99),
        (125, 80),
        (143, 76),
        (522, 1),
        (523, 0),
        (3000, 0),
    ] {
        assert_eq!(score(away), points, "{away} miles");
    }
    // Seattle to Miami is 2,734 miles over the ground.
    let across = miles([976, 463], [8227, 5723]);
    assert!((2650..2800).contains(&across), "{across}");
}

#[test]
fn every_city_is_on_the_map_once_and_apart_from_the_others() {
    let cities = every();
    assert!(cities.len() >= 150);
    let (mut names, mut asked) = (HashSet::new(), HashSet::new());
    for (i, city) in cities.iter().enumerate() {
        let of = format!("{}, {}", city.name, city.state);
        assert!(city.at.iter().zip(&MAP).all(|(k, edges)| edges.contains(k)));
        assert!(names.insert(of.clone()), "{of} is there twice");
        assert!(asked.insert(ask(city)), "{of} is asked for as another is");
        for near in &cities[..i] {
            let apart = miles(city.at, near.at);
            assert!(apart >= 20, "{of} is {apart} miles from {}", near.name);
        }
    }
}

#[test]
fn no_city_comes_back_until_every_other_has_been_asked_for() {
    let (_root, db, _) = ready();
    // The demo's own days count too.
    let mut times = std::collections::HashMap::new();
    for row in db
        .platform
        .all("SELECT day FROM games_pin_city_days", [])
        .unwrap()
    {
        for city in puzzle(&db, dispatch_core::db::s(&row, "day"))
            .unwrap()
            .cities
        {
            *times.entry((city.name, city.state)).or_insert(0) += 1;
        }
    }
    let every = every().len();
    let mut day = 0;
    while times.len() < every {
        day += 1;
        let of = format!("2001-01-{day:03}");
        let first = puzzle(&db, &of).unwrap();
        assert_eq!(first.cities.len(), ROUNDS);
        assert_eq!(puzzle(&db, &of).unwrap().cities, first.cities);
        for city in first.cities {
            *times.entry((city.name, city.state)).or_insert(0) += 1;
        }
        assert!(day <= every);
    }
    let asked: usize = times.values().sum();
    assert!(asked < every + ROUNDS, "{asked} asked to reach {every}");
}

#[test]
fn a_day_asks_for_one_city_at_a_time_and_adds_up_its_five_pins() {
    let (_root, db, mut c) = ready();
    c.acting.id = testing::owner_of(&db, &c.dsp.id, "pins@example.test", "Player").unwrap();
    let mut shown = board(&db, &c, None).unwrap();
    let day = shown.day.clone();
    let cities = puzzle(&db, &day).unwrap().cities;
    assert!(shown.rounds.is_empty() && shown.result.is_none());
    for (turn, city) in cities.iter().enumerate() {
        assert_eq!(shown.ask, Some(ask(city)));
        // On the city every time but the last, which is about 125 miles out.
        let out = if turn == 4 { 410 } else { 0 };
        let pin = [city.at[0] + out, city.at[1]];
        shown = board(&db, &c, Some((&day, turn, pin))).unwrap();
        assert_eq!(shown.rounds.len(), turn + 1);
        let round = &shown.rounds[turn];
        assert_eq!((&round.city, &round.state), (&city.name, &city.state));
        assert_eq!((round.at, round.pin), (city.at, pin));
        assert_eq!(shown.result.is_some(), turn == 4);
        // The same pin sent again is refused, and takes nothing.
        let again = board(&db, &c, Some((&day, turn, pin)));
        assert_eq!(again.unwrap_err().code, "pin_city_moved");
        assert_eq!(board(&db, &c, None).unwrap().rounds, shown.rounds);
    }
    assert_eq!(shown.ask, None);
    let points: Vec<_> = shown.rounds.iter().map(|round| round.points).collect();
    assert_eq!(points, [100, 100, 100, 100, 80]);
    assert_eq!(shown.result.unwrap().streak, 1);
    let standing = SCORES.standing(&db, &c.dsp.id, &c.acting.id, &day).unwrap();
    assert_eq!((standing.points, standing.played), (480, 1));
}
