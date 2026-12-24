//! Pairing a phone by the code someone at the DSP showed: what it says of itself, traded for its
//! key.
use super::access::site_dsp;
use crate::backend::{
    phone::{
        numbers::NUMBER_MOST,
        pairing,
        storage::{DeviceStore, Pairing},
    },
    storage::DOMAIN,
};
use dispatch_core::{
    Changes, Error, Result, State,
    db::{self, Store},
    ensure,
    foundation::{crypto, validate as v},
    server::http::{
        input::{Input, Reply},
        route::{Grant, Public},
    },
};
use serde::Serialize;
use std::sync::Arc;

/// The most characters a code may be typed with, spaces or dashes among its letters.
const TYPED_MOST: usize = 16;
/// The most characters a phone's model may be, and the app's version.
const MODEL_MOST: usize = 100;
pub(super) const VERSION_MOST: usize = 40;

/// What pairing answers the phone with: its key, which it keeps and sends with every call, what
/// it's called, and the line it serves.
#[derive(Serialize)]
struct Paired {
    key: String,
    phone: PairedPhone,
    dsp: PairedDsp,
    line: PairedLine,
}
#[derive(Serialize)]
struct PairedPhone {
    id: String,
    name: String,
}
#[derive(Serialize)]
struct PairedDsp {
    name: String,
}
/// The line a phone serves, by its feature's name: Dispatch Phone, or the feature whose own it is.
#[derive(Serialize)]
struct PairedLine {
    name: &'static str,
}
impl PairedLine {
    fn of(line: Option<&str>) -> Self {
        let feature = line.and_then(|line| {
            dispatch_core::manifest::registry()
                .features
                .iter()
                .find(|feature| feature.switch.id == line)
        });
        Self {
            name: feature.map_or(crate::FEATURE.switch.label, |feature| feature.switch.label),
        }
    }
}
/// Pairs a phone by the code someone at the DSP showed: its own number, model and the app's
/// version, then its key, while the line the code pairs to is on: refused as `phones_off`
/// otherwise. What it sends is checked before the database is asked for, and the code by a read
/// (`pairing::opens`), so only a right one takes the write.
pub(super) async fn pair(state: Arc<State>, input: Input, access: Public) -> Result<Reply> {
    v::fields(&input.body, &["code", "number", "model", "version"])?;
    let code = pairing::kept(v::text(&input.body, "code", pairing::LENGTH, TYPED_MOST)?)
        .ok_or_else(|| Error::new("phones_pairing_invalid", 401))?;
    let number = v::text(&input.body, "number", 0, NUMBER_MOST)?.to_owned();
    let model = v::name(&input.body, "model", MODEL_MOST)?;
    let version = v::name(&input.body, "version", VERSION_MOST)?;
    let asked = input.clone();
    let at = move |db: &Store| {
        access.authorize(db, &asked)?;
        site_dsp(db, &asked).map(|(dsp, _)| dsp)
    };
    let dsp = pairing::opens(&state, &input.ip, at, code.clone()).await?;
    let key = pairing::new_key()?;
    let (asked, kept) = (input.clone(), crypto::sha(&key));
    let device = state
        .write(Changes::Domain(dsp.id.clone(), DOMAIN), move |db| {
            let (dsp, on) = site_dsp(db, &asked)?;
            let pairing = Pairing {
                number: &number,
                model: &model,
                app_version: &version,
            };
            let device = db.dsp(&dsp.id)?.transaction(|| {
                let device = db.phones_pair(&dsp.id, &code, &kept, &pairing, db::now())?;
                ensure(on.has(device.line.as_deref()), "phones_off", 403)?;
                Ok(device)
            })?;
            let by = db.phones_paired_by(&dsp.id, &device.id)?;
            db.audit(
                by.as_deref(),
                Some(&dsp.id),
                &device.action("paired"),
                &device.logged(),
            )?;
            Ok(device)
        })
        .await?;
    Reply::of(&Paired {
        key,
        line: PairedLine::of(device.line.as_deref()),
        phone: PairedPhone {
            id: device.id,
            name: device.name,
        },
        dsp: PairedDsp { name: dsp.name },
    })
}
