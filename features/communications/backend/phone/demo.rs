//! What a development or preview DSP shows of its dispatch phone: a stand-in, which no app holds,
//! with a few texts it received this morning, one of them answering what an automation sent. A text Dispatch
//! sends from it is delivered at once (`outbox::send`).
use super::{
    model::{By, Direction, Outgoing},
    outbox,
    storage::{DeviceStore, Reported},
};
use dispatch_core::{
    Result,
    db::{self, Store},
};

pub fn demo(db: &Store, dsp: &str, _timezone: &str) -> Result<()> {
    let now = db::now();
    let minutes = |m: i64| now - m * 60 * 1000;
    let received = [
        ("+12065550190", "Done with lunch, back on route", 62),
        ("+14255550199", "Hi is this dispatch? I start Monday", 41),
        ("+14255550131", "Gate code at Lakeview isn't working", 18),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (number, body, ago))| Reported {
        client_id: format!("demo-{index}"),
        direction: Direction::In,
        number: number.into(),
        body: body.into(),
        at: minutes(ago),
        files: Vec::new(),
    })
    .collect();
    db.phones_demo(dsp, "+12065550100", received, now)?;
    let Some(phone) = db.phones_devices(dsp, None)?.into_iter().next() else {
        return Ok(());
    };
    let reminder = Outgoing {
        to: "+14255550199".into(),
        body: "You're scheduled tomorrow at 9:40 AM".into(),
        files: Vec::new(),
        gif: None,
        by: By::Automation {
            id: "demo-shift-reminder".into(),
            name: "Shift reminder".into(),
            phone: phone.id,
        },
        line: None,
    };
    outbox::send(db, dsp, &reminder, minutes(55))?;
    Ok(())
}
