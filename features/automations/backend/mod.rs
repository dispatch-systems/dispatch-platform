//! Automations's logic. It is private to the crate: `feature.rs` re-exports what the app or a
//! declared dependant uses.
use dispatch_core::{
    Result,
    db::{Store, now},
    server::cache::DataDomain,
};

pub(crate) mod audience;
pub(crate) mod delivery;
pub(crate) mod employee;
pub(crate) mod manual;
pub(crate) mod reading;
pub(crate) mod runs;
pub(crate) mod storage;
pub(crate) mod templates;

#[cfg(test)]
#[path = "../tests/backend/support.rs"]
pub(crate) mod support;

/// What a development or preview DSP starts with: a Shift reminder, off, so it sends nothing
/// until someone switches it on, from its first connected phone if it has one yet.
pub fn demo(db: &Store, dsp: &str, _timezone: &str) -> Result<()> {
    let phones = match dispatch_communications_contract::for_dsp(db, dsp)? {
        Some(sender) => sender.phones(db, dsp)?,
        None => Vec::new(),
    };
    let reminder = storage::Written {
        options: Default::default(),
        name: templates::SHIFT_REMINDER.name.into(),
        enabled: false,
        send_at: templates::SHIFT_REMINDER.send_at.into(),
        backups: false,
        phone: phones
            .into_iter()
            .next()
            .map(|phone| phone.id)
            .unwrap_or_default(),
        message: templates::SHIFT_REMINDER.message.into(),
    };
    let id = templates::SHIFT_REMINDER.id;
    storage::AutomationsStore::add_automation(db, dsp, id, &reminder, "", now())?;
    Ok(())
}

/// What its writes change: a DSP's automations and their runs.
pub const DOMAIN: DataDomain = DataDomain::new("automations");
