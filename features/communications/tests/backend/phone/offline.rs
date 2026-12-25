//! A phone not heard from for half an hour of the day where its DSP is is a trouble, by its own
//! name once there are several, and one a stand-in holds never is.
use super::offline;
use crate::backend::phone::{
    storage::{DeviceStore, Pairing},
    support::{paired, store},
};
use dispatch_core::{foundation::clock, testing};

#[test]
fn a_phone_unheard_from_in_the_day_is_offline() {
    let (_root, db, id) = store();
    let dsp = db.find_dsp(&id).unwrap();
    let zone = clock::zone(&dsp.timezone).unwrap();
    let at = |hour, minute| {
        let time = clock::date("2026-10-20").unwrap().at(hour, minute, 0, 0);
        clock::instant(&zone, time).unwrap()
    };
    let words = |now| -> Vec<String> {
        let found = offline(&db, &dsp, now).unwrap();
        found.into_iter().map(|trouble| trouble.words).collect()
    };
    db.phones_demo(&id, "+15550100001", Vec::new(), 1_000)
        .unwrap();
    assert!(words(at(12, 0)).is_empty(), "the demo's");

    let first = paired(&db, &id, "first", "+15550100002");
    db.phones_seen(&id, &first.id, at(6, 0)).unwrap();
    assert!(words(at(7, 29)).is_empty(), "off overnight");
    assert_eq!(words(at(7, 30)), ["Dispatch Phone offline"]);
    assert_eq!(words(at(20, 59)), ["Dispatch Phone offline"]);
    assert!(words(at(21, 0)).is_empty(), "the night");
    db.phones_seen(&id, &first.id, at(11, 31)).unwrap();
    assert!(words(at(12, 0)).is_empty(), "heard from since");

    let owner = testing::a_user(&db);
    let pairing = Pairing {
        number: "+15550100003",
        model: "Pixel 8a",
        app_version: "1.0.0",
    };
    db.phones_new_pairing(&id, None, &owner, "another", 1_000)
        .unwrap();
    let second = db
        .phones_pair(&id, "another", "second", &pairing, 2_000)
        .unwrap();
    db.phones_seen(&id, &second.id, at(11, 0)).unwrap();
    assert_eq!(words(at(12, 0)), [format!("{} offline", second.name)]);
}
