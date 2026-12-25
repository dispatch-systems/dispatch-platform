//! Keeping a live read: today is judged as it's written, not as its reading started.
use super::*;
use crate::testing;
use jiff::ToSpan;
use serde_json::json;

#[test]
fn a_read_whose_day_ended_before_it_was_written_is_refused_changing_nothing() {
    testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, db, dsp) = testing::bootstrapped();
    db.set_profile(
        &dsp,
        json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
    )
    .unwrap();
    // Read and shaped as yesterday's snapshot, as one is until its day ends where the DSP is.
    let yesterday = (routes_today(&db, &dsp).unwrap() - 1.days()).to_string();
    let request = day_request(&db, &dsp, &yesterday, Mode::Snapshot).unwrap();
    let read = dispatch_cortex::routes::fixture(&request).unwrap();
    let mut shaped = Shaped::new(read, &request).unwrap();
    let refused = keep(&db, &dsp, &mut shaped, None).unwrap_err();
    assert_eq!(refused.code, "routes_day_not_available");
    let live = db.routes_live_db(&dsp).unwrap();
    for table in ["route_publications", "itineraries", "drivers"] {
        let held = live
            .count(&format!("SELECT count(*) FROM {table}"), [])
            .unwrap();
        assert_eq!(held, 0, "{table}");
    }
}

/// Every row the DSP's live route data holds, by table, without the ID its publication is given,
/// which stands for its job's too.
fn held(db: &Store, dsp: &str) -> Vec<Vec<Value>> {
    let live = db.routes_live_db(dsp).unwrap();
    let tables = crate::FEATURE.tables.iter();
    let (_, tables) = tables.clone().find(|(of, _)| *of == "routelive").unwrap();
    let rows = |table: &&str| {
        // A response's bytes read as none unless spelled out.
        let columns = match *table {
            "route_raw" => "*,hex(body) AS bytes",
            _ => "*",
        };
        let mut rows = live
            .all(&format!("SELECT {columns} FROM {table}"), [])
            .unwrap();
        for row in &mut rows {
            let row = row.as_object_mut().unwrap();
            let given: &[&str] = match *table {
                "route_publications" => &["id", "job_id"],
                _ => &["publication_id"],
            };
            for column in given {
                row.remove(*column);
            }
        }
        rows.sort_by_key(Value::to_string);
        rows
    };
    tables.iter().map(rows).collect()
}

#[tokio::test]
async fn a_read_compared_ahead_keeps_what_one_asked_row_by_row_does() {
    testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let ready = || {
        let (root, db, dsp) = testing::bootstrapped();
        db.set_profile(
            &dsp,
            json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
        )
        .unwrap();
        (root, db, dsp)
    };
    let ((_ahead, ahead, a), (_asked, asked, b)) = (ready(), ready());
    let state = State::new(ahead.config.clone()).unwrap();
    let today = routes_today(&ahead, &a).unwrap().to_string();
    let request = day_request(&ahead, &a, &today, Mode::Snapshot).unwrap();
    let first = dispatch_cortex::routes::fixture(&request).unwrap();
    let details: Vec<Value> = (first.itineraries.iter())
        .map(|i| serde_json::from_str(&i.detail.text().unwrap()).unwrap())
        .collect();
    let mut seed = 0x5eed_u64;
    let mut one_in = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.is_multiple_of(n)
    };
    let mut stale = None;
    for after in 0..60 {
        // Each read has the day's rows as they first were but for those that chance changes: a
        // task's state, one named twice or gone, a stop gone, an address one of the two itineraries
        // sends otherwise, and an itinerary off the list.
        let mut read = first.clone();
        read.finished_at += after;
        for (itinerary, detail) in read.itineraries.iter_mut().zip(&details) {
            let mut detail = detail.clone();
            for stop in detail["itineraryDetails"]["stops"].as_array_mut().unwrap() {
                let tasks = stop["tasks"].as_array_mut().unwrap();
                if one_in(4) {
                    tasks[0]["taskState"] = json!("UNDELIVERABLE");
                }
                if one_in(6) {
                    let mut again = tasks[0].clone();
                    again["taskState"] = json!("RETURNED");
                    tasks.push(again);
                }
                if one_in(6) {
                    tasks.pop();
                }
            }
            if one_in(6) {
                detail["itineraryDetails"]["stops"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }
            if one_in(3) {
                detail["addresses"][0]["address1"] = json!("9 Moved St");
            }
            itinerary.detail =
                dispatch_cortex::routes::Detail::of_text(&detail.to_string()).unwrap();
        }
        if one_in(6) {
            read.itineraries.pop();
            read.summaries["itinerarySummaries"]
                .as_array_mut()
                .unwrap()
                .pop();
        }
        let shaped = Shaped::new(read.clone(), &request).unwrap();
        let (mut shaped, compared) = compare(&state, &a, shaped, |_| Ok(())).await.unwrap();
        // Now and then one found against an earlier read, as another was kept in between.
        let (compared, late) = match one_in(5) {
            true => (stale.take(), compared),
            false => (compared, None),
        };
        let kept = keep(&ahead, &a, &mut shaped, compared.as_ref()).unwrap();
        let mut shaped = Shaped::new(read, &request).unwrap();
        let expected = keep(&asked, &b, &mut shaped, None).unwrap();
        assert_eq!(kept.counts, expected.counts, "read {after}");
        assert_eq!(kept.data_changed, expected.data_changed, "read {after}");
        assert_eq!(held(&ahead, &a), held(&asked, &b), "read {after}");
        stale = late.or(stale);
    }
    // A read just as the one held leaves nothing to write, or to ask as it's written.
    let mut again = first.clone();
    for after in [100, 101] {
        again.finished_at = first.finished_at + after;
        let shaped = Shaped::new(again.clone(), &request).unwrap();
        let (mut shaped, compared) = compare(&state, &a, shaped, |_| Ok(())).await.unwrap();
        keep(&ahead, &a, &mut shaped, compared.as_ref()).unwrap();
        if after == 101 {
            let changes = compared.unwrap().changes;
            assert!(changes.addresses.is_empty());
            for itinerary in &shaped.itineraries {
                let changed = changes.of(&itinerary.id).unwrap();
                assert!(changed.stops.is_empty() && changed.tasks.is_empty());
                assert!(!changed.gone);
            }
        }
    }
}
