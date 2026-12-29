//! Anonymous client-reported totals since restart. No records keyed by person,
//! DSP, address or location. These operational counters are not a coverage sample.
use super::overlay;
use dispatch_core::{
    Error, Result, State, db, ensure,
    foundation::validate,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Grant},
    },
};
use serde_json::json;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Default, serde::Serialize)]
struct Counts {
    direct: u64,
    nearby: u64,
    missing: u64,
    failed: u64,
    copies: u64,
    // Inclusive upper limits, in ms. Last bucket also holds timeouts.
    times: [u64; 10],
}
static TOTALS: LazyLock<(i64, Mutex<[Counts; 2]>)> =
    LazyLock::new(|| (db::now(), Mutex::default()));

pub(crate) async fn report(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    state
        .read(move |db| {
            let member = access.authorize(db, &input)?;
            ensure(member.has(overlay::ADDRESSES), "not_found", 404)?;
            validate::fields(&input.query, &[])?;
            validate::fields(&input.body, &["mobile", "samples"])?;
            let mobile = input.body["mobile"]
                .as_bool()
                .ok_or_else(|| Error::new("invalid_input", 400))?;
            let rows = input.body["samples"]
                .as_array()
                .ok_or_else(|| Error::new("invalid_input", 400))?;
            ensure((1..=64).contains(&rows.len()), "invalid_input", 400)?;
            let mut counts = Counts::default();
            for sample in rows {
                validate::fields(sample, &["result", "bucket"])?;
                let bucket = validate::integer(sample, "bucket", 0, 9)? as usize;
                match validate::text(sample, "result", 1, 8)? {
                    "direct" => counts.direct += 1,
                    "nearby" => counts.nearby += 1,
                    "missing" => counts.missing += 1,
                    "failed" => counts.failed += 1,
                    "copy" => {
                        counts.copies += 1;
                        continue;
                    }
                    _ => return Err(Error::new("invalid_input", 400)),
                }
                counts.times[bucket] += 1;
            }
            let mut totals = TOTALS.1.lock().unwrap_or_else(|e| e.into_inner());
            let target = &mut totals[usize::from(mobile)];
            target.direct += counts.direct;
            target.nearby += counts.nearby;
            target.missing += counts.missing;
            target.failed += counts.failed;
            target.copies += counts.copies;
            for (i, n) in counts.times.iter().enumerate() {
                target.times[i] += n;
            }
            Ok(Reply::ok())
        })
        .await
}

pub(crate) fn totals() -> Reply {
    let totals = TOTALS.1.lock().unwrap_or_else(|e| e.into_inner());
    Reply::json(json!({"since":TOTALS.0,"desktop":totals[0],"mobile":totals[1]}))
}
