//! What a notice has no room for goes in the next look's, and none is told of twice.
use super::*;
use crate::{foundation::crypto, testing};

#[test]
fn what_one_notice_has_no_room_for_goes_in_the_next() {
    testing::install(&[], &[]);
    let (_root, db, dsp) = testing::bootstrapped();
    let broken = (0..=LINES_MOST).map(|n| Trouble {
        id: format!("{dsp}:{n:02}"),
        words: format!("Collection {n:02} failed"),
    });
    let found: Vec<Found> = vec![(Some(dsp.clone()), broken.collect())];
    for minute in 1..=4 {
        db.keep_troubles(&found, minute * 60_000).unwrap();
    }
    let sent: Vec<(String, String)> = db
        .platform
        .query_as(
            "SELECT id,encrypted_message FROM outbox WHERE kind='trouble' ORDER BY rowid",
            [],
        )
        .unwrap();
    let lines: Vec<usize> = sent
        .iter()
        .map(|(id, message)| crypto::decrypt(&db.key, id, message).unwrap())
        .map(|mail| mail["text"].as_str().unwrap().matches(" failed · ").count())
        .collect();
    assert_eq!(lines, [LINES_MOST, 1]);
}
