//! What Automations's backend tests start from: a platform with one DSP and Automations on, and
//! stand-ins for what it reads of other features, each as a test says: who people are
//! (`directory`), who is scheduled (`scheduled_shifts`) and the texts it asks Dispatch Phone for
//! (`automated_texts`).
use dispatch_communications_contract::{
    AutomatedTexts, ChatMember, ChatWorkspace, Outcome, Phone as Connected, Progress, Request,
    Unready,
};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    db::Store,
    manifest::{
        Feature, feature, mandatory, optional,
        people::{Directory, Everyone, Person, PersonRole, Photo, Source, SourceInfo},
    },
    testing,
};
use dispatch_shifts_contract::{Day, Kind, ScheduledShifts, Shift};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

/// The source whose IDs name the stand-ins' drivers.
pub const DRIVERS: Source = Source::new(&SourceInfo {
    id: "drivers",
    label: "Drivers",
    order: 90,
});

/// What a stand-in knows of each DSP, by its ID: nothing until a test says.
struct Known<T>(Mutex<BTreeMap<String, T>>);
impl<T: Default> Known<T> {
    const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }
    fn of<R>(&self, dsp: &str, with: impl FnOnce(&mut T) -> R) -> R {
        let mut known = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        with(known.entry(dsp.to_owned()).or_default())
    }
}

static NAMING: Feature = Feature {
    switch: mandatory("naming", "Naming"),
    exposes: &[dispatch_core::expose!(
        dyn Directory,
        &Naming,
        "directory",
        "Who people are, as a test says.",
    )],
    ..feature("naming")
};
struct Naming;
static PEOPLE: Known<Vec<Person>> = Known::new();
static UNREADABLE: Known<bool> = Known::new();
/// Has reading who the DSP's people are fail.
pub fn unreadable(dsp: &str) {
    UNREADABLE.of(dsp, |known| *known = true);
}
impl Directory for Naming {
    fn everyone(&self, _: &Store, dsp: &str) -> Result<Everyone> {
        if UNREADABLE.of(dsp, |known| *known) {
            return Err(Error::new("directory_unreadable", 500));
        }
        Ok(Everyone::new(
            PEOPLE.of(dsp, |known| known.clone()),
            BTreeMap::new(),
        ))
    }
    fn photo(&self, _: &Store, _: &str, _: &str) -> Result<Option<Photo>> {
        Ok(None)
    }
    fn add_phone(&self, _: &Store, _: &Context, _: &str, _: &str) -> Result<()> {
        Err(Error::new("not_found", 404))
    }
}

pub static ROSTER: Feature = Feature {
    switch: optional("roster", "Roster", &[]),
    exposes: &[dispatch_core::expose!(
        dyn ScheduledShifts,
        &Roster,
        "scheduled_shifts",
        "Who is scheduled, as a test says.",
    )],
    ..feature("roster")
};
struct Roster;
/// Each day a test's schedule holds, when it was last read, and the reads asked for since,
/// by their keys.
#[derive(Default)]
struct Scheduled {
    days: BTreeMap<String, Day>,
    asked: Vec<String>,
}
static SCHEDULED: Known<Scheduled> = Known::new();
impl ScheduledShifts for Roster {
    fn source(&self) -> Source {
        DRIVERS
    }
    fn day(&self, _: &Store, dsp: &str, day: &str) -> Result<Option<Day>> {
        Ok(SCHEDULED.of(dsp, |known| known.days.get(day).cloned()))
    }
    fn read_again(&self, _: &Store, dsp: &str, key: &str) -> Result<()> {
        SCHEDULED.of(dsp, |known| known.asked.push(key.to_owned()));
        Ok(())
    }
}

static PHONE: Feature = Feature {
    switch: optional("phone", "Phone", &[]),
    exposes: &[dispatch_core::expose!(
        dyn AutomatedTexts,
        &Phone,
        "automated_texts",
        "The texts asked for, as a test reads them.",
    )],
    ..feature("phone")
};
struct Phone;
/// A text asked for: its key, its automation's name, its number and what it says.
pub type AskedText = (String, String, String, String);
static TEXTS: Known<Vec<AskedText>> = Known::new();
/// What a member holds to text from the stand-in's phone themselves.
pub const TEXTING: &str = "phone.use";
/// The one phone the stand-in has connected.
pub const DESK: &str = "phone_desk";
pub const CHAT: Source = Source::new(&SourceInfo {
    id: "slack",
    label: "Chat",
    order: 80,
});
fn remember(dsp: &str, text: AskedText) -> bool {
    TEXTS.of(dsp, |known| {
        if known.iter().any(|other| other.0 == text.0) {
            return false;
        }
        known.push(text);
        true
    })
}

impl AutomatedTexts for Phone {
    fn progress(
        &self,
        _: &Store,
        _: &str,
        _: &str,
        _: &[&str],
    ) -> Result<HashMap<String, Progress>> {
        Ok(HashMap::new())
    }
    fn ask_audited(
        &self,
        db: &Store,
        dsp: &str,
        request: Request<'_>,
        audit: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        if self.ask(db, dsp, request)? {
            audit()?;
        }
        Ok(())
    }
    fn sms_destination(&self, number: &str) -> Option<String> {
        let digits: String = number.chars().filter(char::is_ascii_digit).collect();
        match (number.starts_with('+'), digits.len()) {
            (true, 8..=15) => Some(format!("+{digits}")),
            (false, 10) => Some(format!("+1{digits}")),
            _ => None,
        }
    }
    fn may_chat(&self, _: &Context) -> bool {
        false
    }
    fn workspaces(&self, _: &Store, _: &str) -> Result<Vec<ChatWorkspace>> {
        Ok(vec![ChatWorkspace {
            id: "T1".into(),
            name: "Drivers".into(),
            members: vec![ChatMember {
                id: "U1".into(),
                name: "Aisha".into(),
            }],
        }])
    }
    fn phones(&self, _: &Store, _: &str) -> Result<Vec<Connected>> {
        Ok(vec![Connected {
            id: DESK.into(),
            name: "Desk".into(),
            number: "+12065550100".into(),
            online: true,
        }])
    }
    fn unready(&self, _: &Store, _: &str, from: &str) -> Result<Option<Unready>> {
        Ok((from != DESK).then_some(Unready::NoPhone))
    }
    fn may_text(&self, _: &Store, c: &Context, from: &str) -> Result<bool> {
        Ok(from == DESK && c.can(TEXTING))
    }
    fn ask(&self, _: &Store, dsp: &str, request: Request<'_>) -> Result<bool> {
        let (key, name, to, body) = match request {
            Request::Sms(text) => {
                dispatch_core::ensure(text.from == DESK, "phones_none", 409)?;
                (text.key, text.name, text.to.into(), text.body)
            }
            Request::Slack(text) => (
                text.key,
                text.name,
                format!("{}:{}", text.team, text.user),
                text.body,
            ),
        };
        Ok(remember(dsp, (key.into(), name.into(), to, body.into())))
    }
    fn outcomes(
        &self,
        _: &Store,
        dsp: &str,
        _: &str,
        keys: &[String],
    ) -> Result<Vec<(String, Outcome)>> {
        Ok(TEXTS.of(dsp, |known| {
            keys.iter()
                .filter(|key| known.iter().any(|text| &text.0 == *key))
                .map(|key| (key.clone(), Outcome::Delivered))
                .collect()
        }))
    }
}

/// A platform with one DSP, Automations and every stand-in on for it, and its server's state.
pub fn started() -> (impl Drop, Arc<State>, String) {
    testing::install(&[], &[&crate::FEATURE, &NAMING, &ROSTER, &PHONE]);
    let (root, store, dsp) = testing::bootstrapped();
    let config = store.config.clone();
    drop(store);
    (root, State::new(config).unwrap(), dsp)
}
/// A driver the DSP knows by their ID `id` of the stand-in's source, texted at `phone`.
pub fn driver(code: &str, name: &str, id: &str, phone: Option<&str>) -> Person {
    Person {
        code: code.into(),
        name: name.into(),
        names: vec![name.into()],
        role: PersonRole::Driver,
        title: None,
        ids: BTreeMap::from([(DRIVERS, vec![id.into()])]),
        emails: Vec::new(),
        phones: phone.into_iter().map(str::to_owned).collect(),
        added_phones: Vec::new(),
        confirmed: true,
        photo: None,
    }
}
/// The driver `id`'s shift, starting at `start` minutes after midnight.
pub fn shift(id: &str, name: &str, kind: Kind, start: i64, published: bool) -> Shift {
    Shift {
        driver_id: id.into(),
        driver_name: Some(name.into()),
        kind,
        shift_name: "Morning".into(),
        start_minute: start,
        end_minute: start + 600,
        published,
    }
}
/// Has the stand-ins answer who the DSP's `people` are.
pub fn know(state: &State, dsp: &str, people: Vec<Person>) {
    PEOPLE.of(dsp, |known| *known = people);
    state.changed(Some(dsp));
}
/// Has the schedule hold `shifts` on `day`, as read at `read_at`.
pub fn schedule(dsp: &str, day: &str, read_at: i64, shifts: Vec<Shift>) {
    let read = Day { read_at, shifts };
    SCHEDULED.of(dsp, |known| {
        known.days.insert(day.to_owned(), read);
    });
}
/// The reads of the schedule asked for, by their keys.
pub fn reads(dsp: &str) -> Vec<String> {
    SCHEDULED.of(dsp, |known| known.asked.clone())
}
/// The texts asked of Dispatch Phone, in the order asked.
pub fn texts(dsp: &str) -> Vec<AskedText> {
    TEXTS.of(dsp, |known| known.clone())
}
