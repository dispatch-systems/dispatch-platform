//! An itinerary's work phone as shaping takes it from a read: the day's list's record of its driver,
//! else the itinerary's own, by its last ten digits; and the one it keeps when a read shows none,
//! of two stores of its day merged.
use super::*;
use crate::backend::shaping::Shaper;
use dispatch_cortex::routes::{Capture, Collection, Mode, Request, fixture};
use serde_json::Value;

/// The fixture's day: two drivers, the list and each itinerary showing each on a phone of their
/// own, 206-555-0190 and 206-555-0191.
fn day() -> Capture {
    let request = Request {
        collection: Collection::Routes,
        mode: Mode::Final,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Northline Logistics".into(),
        dsp_abbreviation: "NLOG".into(),
        service_area_id: None,
        provider: None,
    };
    fixture(&request).unwrap()
}
/// Each itinerary's work phone in `read`'s rows, as shaped.
fn phones(read: &Capture) -> Vec<Option<String>> {
    let shaper = Shaper::new(&read.lists.summaries);
    let shaped = read.itineraries.iter().map(|i| shaper.shape(i).unwrap());
    shaped
        .map(|itinerary| {
            let mut columns = itinerary.rows.columns.iter();
            let (_, phone) = columns.find(|(c, _)| c == "work_phone")?;
            phone.as_str().map(str::to_owned)
        })
        .collect()
}
/// `read`'s `n`th itinerary's response with its driver's record showing `phone`, or none.
fn own(read: &mut Capture, n: usize, phone: Option<&str>) {
    let mut response: Value =
        serde_json::from_str(&read.itineraries[n].detail.text().unwrap()).unwrap();
    response["transporters"][0]["workPhoneNumber"] = json!(phone);
    read.itineraries[n].detail =
        dispatch_cortex::routes::Compressed::of_text(&response.to_string()).unwrap();
}

#[test]
fn an_itinerarys_work_phone_is_its_drivers_on_the_days_list_else_its_own() {
    let shown = |phone: &str| Some(phone.to_owned());
    assert_eq!(phones(&day()), [shown("2065550190"), shown("2065550191")]);

    // The list's, as written however, before the itinerary's own.
    let mut read = day();
    read.lists.summaries["transporters"][0]["workPhoneNumber"] = json!("+1 (206) 555-0192");
    own(&mut read, 0, Some("2065550193"));
    // A record on the list without a phone, or with too few digits, gives way to the itinerary's.
    let listed = read.lists.summaries["transporters"][1]
        .as_object_mut()
        .unwrap();
    listed.remove("workPhoneNumber");
    own(&mut read, 1, Some("12065550194"));
    assert_eq!(phones(&read), [shown("2065550192"), shown("2065550194")]);
    read.lists.summaries["transporters"][1]["workPhoneNumber"] = json!("555-0195");
    assert_eq!(phones(&read)[1], shown("2065550194"));

    // A driver the list doesn't name has the itinerary's; one neither shows a phone for, none.
    read.lists.summaries["transporters"] = json!([]);
    own(&mut read, 1, None);
    assert_eq!(phones(&read), [shown("2065550193"), None]);
}

#[test]
fn of_two_reads_merged_a_phone_the_later_gives_a_driver_is_kept_by_no_other_driver() {
    let (first, second) = ("2065550190", "2065550191");
    let stored = |collected_at: &str, itineraries: &[(&str, &str, &str)]| {
        let itineraries = itineraries.iter().map(|(itinerary, driver, phone)| {
            let phone = Some((*phone).to_owned());
            ((*itinerary).to_owned(), ((*driver).to_owned(), phone))
        });
        Stored {
            collected_at: collected_at.into(),
            itineraries: itineraries.collect(),
        }
    };
    // The later read gives the first phone to the second driver. The earlier gives that itinerary
    // the second phone, the first to an itinerary of the first driver's and another of the
    // second's, neither of which the later holds, and the second to a third driver.
    let later = || {
        stored(
            "2026-09-25T18:05:00.000Z",
            &[("itinerary-2", "driver-2", first)],
        )
    };
    let earlier = || {
        let itineraries = [
            ("itinerary-1", "driver-1", first),
            ("itinerary-2", "driver-2", second),
            ("itinerary-3", "driver-2", first),
            ("itinerary-4", "driver-3", second),
        ];
        stored("2026-09-25T18:00:00.000Z", &itineraries)
    };
    // A read showing no phone keeps the first phone on the second driver's itineraries alone.
    let read = [
        ("itinerary-1", "driver-1", None),
        ("itinerary-2", "driver-2", None),
        ("itinerary-3", "driver-2", None),
        ("itinerary-4", "driver-3", None),
    ];
    let want = [
        ("itinerary-2", first),
        ("itinerary-3", first),
        ("itinerary-4", second),
    ];
    let want = want.map(|(itinerary, phone)| (itinerary.to_owned(), phone.to_owned()));
    for merged in [later().with(earlier()), earlier().with(later())] {
        assert_eq!(merged.kept(&read), BTreeMap::from(want.clone()));
    }
}
