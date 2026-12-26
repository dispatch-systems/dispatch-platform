//! Phone numbers, each written one way as the phone side writes them (`phone::numbers::normal`):
//! how one reads (`shown`); the ten digits Routes keeps a work phone by (`ten_digits`), and back
//! (`work_number`); and what one of the DSP's lines keeps of the numbers that text it, and what its
//! phones are called, to read its texts by (`Numbers`).
use super::{model::TextConversation, reading, storage::ContactStore};
use crate::{
    api::types::Conversation,
    backend::{
        model::ConversationKind,
        people::People,
        phone::storage::{Device, DeviceStore},
    },
};
use dispatch_core::{Result, db::Store};
use std::collections::{BTreeSet, HashMap};

/// What one of the DSP's lines keeps of the numbers that text it, and what its phones are called,
/// to read its texts by.
pub struct Numbers {
    contacts: HashMap<String, String>,
    blocked: BTreeSet<String>,
    phones: HashMap<String, String>,
}
impl Numbers {
    /// The line `line`'s: Dispatch Phone's own for none.
    pub fn read(db: &Store, dsp: &str, line: Option<&str>) -> Result<Self> {
        let phones = phone_names(db, dsp, line)?;
        Self::with_phones(db, dsp, line, phones)
    }
    /// Contacts shows saved names and blocked numbers, but never names a sending phone.
    pub(super) fn for_contacts(db: &Store, dsp: &str, line: Option<&str>) -> Result<Self> {
        Self::with_phones(db, dsp, line, HashMap::new())
    }
    /// The inbox also lists these phones, in pairing order, with their health as of the answer.
    pub fn for_inbox(db: &Store, dsp: &str, line: Option<&str>) -> Result<(Self, Vec<Device>)> {
        let devices = db.phones_devices(dsp, line)?;
        let phones = devices
            .iter()
            .map(|device| (device.id.clone(), device.name.clone()))
            .collect();
        Ok((Self::with_phones(db, dsp, line, phones)?, devices))
    }
    fn with_phones(
        db: &Store,
        dsp: &str,
        line: Option<&str>,
        phones: HashMap<String, String>,
    ) -> Result<Self> {
        Ok(Self {
            contacts: db.communications_contacts(dsp, line)?.into_iter().collect(),
            blocked: db.communications_blocked(dsp, line)?,
            phones,
        })
    }
    /// The name the line saved for `number`, if it did.
    pub fn contact(&self, number: &str) -> Option<&str> {
        self.contacts.get(number).map(String::as_str)
    }
    /// Every number the line saved a name for.
    pub fn contacts(&self) -> impl Iterator<Item = &str> {
        self.contacts.keys().map(String::as_str)
    }
    pub fn blocked(&self, number: &str) -> bool {
        self.blocked.contains(number)
    }
    /// Every number blocked.
    pub fn all_blocked(&self) -> impl Iterator<Item = &str> {
        self.blocked.iter().map(String::as_str)
    }
    /// What the line's phone `id` is called, while it's paired.
    pub fn phone(&self, id: &str) -> Option<&str> {
        self.phones.get(id).map(String::as_str)
    }
}

fn phone_names(db: &Store, dsp: &str, line: Option<&str>) -> Result<HashMap<String, String>> {
    Ok(db
        .phones_devices(dsp, line)?
        .into_iter()
        .map(|device| (device.id, device.name))
        .collect())
}

/// Today's Routes needs only the sending phones' names when every conversation is a driver's
/// work conversation. A number conversation still uses contacts and blocks even with a driver ID.
pub(super) fn route_conversations(
    db: &Store,
    people: &People,
    dsp: &str,
    kept: Vec<TextConversation>,
) -> Result<Vec<Conversation>> {
    let numbers = if kept.iter().all(|each| {
        each.kind == ConversationKind::Work && each.driver.is_some() && each.line.is_none()
    }) {
        Numbers {
            phones: phone_names(db, dsp, None)?,
            contacts: HashMap::new(),
            blocked: BTreeSet::new(),
        }
    } else {
        Numbers::read(db, dsp, None)?
    };
    reading::conversations(db, people, &numbers, dsp, kept)
}

/// `number` as it reads: `(425) 555-0199` for a North American one, else as kept.
pub fn shown(number: &str) -> String {
    match ten_digits(number) {
        Some(ten) => format!("({}) {}-{}", &ten[..3], &ten[3..6], &ten[6..]),
        None => number.to_owned(),
    }
}

/// A work phone's number as texts write it, from its ten digits as Routes keeps it.
pub fn work_number(ten: &str) -> String {
    format!("+1{ten}")
}

/// A number's ten digits, as Routes keeps a work phone's: only a North American one, `+1` and
/// ten digits, can be one.
pub fn ten_digits(number: &str) -> Option<String> {
    let ten = number.strip_prefix("+1")?;
    (ten.len() == 10 && ten.bytes().all(|b| b.is_ascii_digit())).then(|| ten.to_owned())
}
