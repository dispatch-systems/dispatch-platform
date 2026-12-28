//! Live Route Data's settings as its backend reads them, against a real store in a temporary
//! directory: what Settings saves for a DSP, each field by its id, and the schedules it refuses.
use super::*;
use dispatch_core::manifest::Days;
use dispatch_core::{settings, testing};
use jiff::civil::Weekday::{self, *};
use serde_json::json;

#[test]
fn reads_what_settings_saves_and_refuses_no_day_or_a_window_past_midnight() {
    testing::install(
        &[&dispatch_cortex::COLLECTOR],
        &[&dispatch_routes::FEATURE, &crate::FEATURE],
    );
    let (_root, store, dsp) = testing::bootstrapped();
    let read = || collection(&store, &dsp).unwrap().schedule().unwrap();
    let schedule = |days: &[Weekday], start, stop, seconds: u64| {
        Schedule::new(Days::of(days), start, stop, Duration::from_secs(seconds)).unwrap()
    };
    // Its defaults, until the DSP saves one: every day from eight until nine, every minute.
    let every_day = [
        Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday,
    ];
    let defaults = schedule(&every_day, "08:00", "21:00", 60);
    assert_eq!(read(), defaults);
    let owner = testing::a_user(&store);
    // No day, or a stop no later than its start, as given or against the start kept, is
    // refused, and nothing is kept.
    for (values, code) in [
        (json!({"days":[]}), "live_route_data_days_required"),
        (
            json!({"start":"09:00","stop":"09:00"}),
            "live_route_data_window_invalid",
        ),
        (
            json!({"start":"22:00","stop":"06:00"}),
            "live_route_data_window_invalid",
        ),
        (json!({"stop":"07:59"}), "live_route_data_window_invalid"),
    ] {
        let refused = settings::save(&store, &dsp, &owner, &COLLECTION, &values, 0, false);
        assert_eq!(
            refused.err().map(|error| error.code).as_deref(),
            Some(code),
            "{values}"
        );
    }
    assert_eq!(read(), defaults);
    let values = json!({
        "days": ["sat", "mon"],
        "start": "05:30",
        "stop": "23:59",
        "every": "0.5",
    });
    settings::save(&store, &dsp, &owner, &COLLECTION, &values, 0, false).unwrap();
    let chosen = schedule(&[Monday, Saturday], "05:30", "23:59", 30);
    assert_eq!(read(), chosen);

    // Keep the old choice for a rollback, even when a changed interval rewrites this record.
    let key = format!("section:{}", COLLECTION.id);
    let db = store.dsp(&dsp).unwrap();
    for old in [false, true] {
        let mut record = json!({"revision": 7, "values": values});
        record["values"]["save_to_history"] = json!(old);
        db.set(&key, &record).unwrap();
        assert_eq!(read(), chosen);
        let changed = json!({"every":"2"});
        let saved = settings::save(&store, &dsp, &owner, &COLLECTION, &changed, 7, false).unwrap();
        let settings::Saved::Saved { revision, values } = saved else {
            panic!("changing the interval needs no confirmation")
        };
        assert_eq!(revision, 8);
        assert!(values.get("save_to_history").is_none());
        let stored = db.setting(&key, Value::Null).unwrap();
        assert_eq!(stored["values"]["save_to_history"], old);
        assert_eq!(read(), schedule(&[Monday, Saturday], "05:30", "23:59", 120));
    }
}
