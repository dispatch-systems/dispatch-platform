//! What the page, a person's sheet and the count read from the DSP's data, gathered once for
//! all of them (`Known`): what every source says of each ID, which IDs count, and each person's IDs.
use super::person::{self, Context};
use super::sources::{self, Days, DriverDepartments, Found, Key, Seen};
use super::{FORMER_AFTER_DAYS, IdRow, current_ids};
use crate::api::types::{GivenRole, Person};
use dispatch_core::{
    Result, State,
    db::Store,
    manifest::people::{Kind, People, Source},
    server::cache::{PEOPLE, Scope},
};
use jiff::ToSpan;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering},
};

/// What Driver Match's own answers are made from: everyone as the sources have them, and the
/// days behind the questions and each sheet.
pub(crate) struct Known {
    pub(super) gathered: Gathered,
    pub(super) days: Days,
}
impl Known {
    pub(crate) fn read(store: &Store, dsp: &str) -> Result<Self> {
        let gathered = gather(store, dsp)?;
        let days = sources::days(&gathered.kinds, store, dsp)?;
        Ok(Self { gathered, days })
    }
    /// The same for each of the DSP's managers, so kept among the DSP's people: a decision, or
    /// whatever a collection brings in, evicts it.
    pub(crate) fn shared(store: &Store, state: &State, dsp: &str) -> Result<Arc<Self>> {
        state.read_cache.shared_sized(
            Scope::tenant(PEOPLE, dsp),
            "driver_match.known".to_owned(),
            state.data_revision.load(Ordering::Relaxed),
            || Self::read(store, dsp),
            |known| Ok(known.size()),
        )
    }
    /// About how many bytes it holds: each ID's own, and each day worked.
    fn size(&self) -> usize {
        let days: usize = self.days.worked.values().map(BTreeSet::len).sum();
        let seen: usize = self.gathered.activity.values().map(BTreeMap::len).sum();
        1024 * (self.gathered.found.len() + self.gathered.rows.len()) + 128 * seen + 64 * days
    }
}

/// Everything read for one answer.
pub(super) struct Gathered {
    pub found: Found,
    pub activity: BTreeMap<Key, BTreeMap<Kind, Seen>>,
    departments: DriverDepartments,
    driving: BTreeSet<Kind>,
    /// The roles someone gave people, by their codes.
    given: BTreeMap<String, GivenRole>,
    /// The first day that still counts as recent.
    recent: String,
    /// The DSP's systems, in their order.
    pub sources: Vec<Source>,
    /// Every ID that counts, of the DSP's systems, as they came.
    pub rows: Vec<IdRow>,
    /// The kinds of data it read, for the days they say, each source's whole history, which the
    /// directory never needs.
    kinds: Vec<&'static People>,
}

/// Reads what every kind of data the DSP has on says, and which of the IDs people hold count:
/// a source no feature on names sits idle, as does an ID a list of people the DSP can reach no
/// longer names; both are kept, and shown nowhere.
pub(super) fn gather(store: &Store, dsp: &str) -> Result<Gathered> {
    let kinds = sources::kinds(store, dsp)?;
    let found = sources::found(&kinds, store, dsp)?;
    let activity = sources::activity(&kinds, store, dsp)?;
    let departments = sources::driver_departments(&kinds, store, dsp)?;
    let driving = sources::driving(&kinds);
    // Counted from what was collected, not from today, so a DSP whose collections pause
    // does not see everyone leave.
    let recent = found
        .values()
        .filter_map(|x| x.last_seen.as_deref())
        .chain(
            activity
                .values()
                .flat_map(|data| data.values().filter_map(|s| s.last.as_deref())),
        )
        .filter_map(|day| dispatch_core::foundation::clock::date(day).ok())
        .max()
        .map(|newest| (newest - FORMER_AFTER_DAYS.days()).to_string())
        .unwrap_or_default();
    let contacts_only = sources::contacts_only(&kinds);
    let db = store.dsp(dsp)?;
    let given = db
        .query_as("SELECT code,role FROM person_roles", [])?
        .into_iter()
        .collect();
    let every: Vec<IdRow> = current_ids(&db)?
        .into_iter()
        .filter(|row| {
            row.key()
                .is_none_or(|key| !contacts_only.contains(&key.0) || found.contains_key(&key))
        })
        .collect();
    let sources = sources::active(&kinds, &found, every.iter().filter_map(IdRow::source));
    let rows = every
        .into_iter()
        .filter(|row| row.source().is_some_and(|source| sources.contains(&source)))
        .collect();
    Ok(Gathered {
        found,
        activity,
        departments,
        driving,
        given,
        recent,
        sources,
        rows,
        kinds,
    })
}

impl Gathered {
    /// Each person's IDs, by their code, in the order used for names and photos.
    pub fn held(&self) -> BTreeMap<&str, Vec<(&IdRow, Source)>> {
        let mut held: BTreeMap<&str, Vec<(&IdRow, Source)>> = BTreeMap::new();
        for row in &self.rows {
            if let Some(source) = row.source() {
                held.entry(&row.code).or_default().push((row, source));
            }
        }
        for ids in held.values_mut() {
            order_ids(ids, &self.found);
        }
        held
    }
    /// One person as the page lists them, from their IDs.
    pub fn person(&self, code: &str, ids: &[(&IdRow, Source)]) -> Person {
        let context = Context {
            found: &self.found,
            activity: &self.activity,
            departments: &self.departments,
            driving: &self.driving,
            given: &self.given,
            recent: &self.recent,
        };
        person::person(code, ids, &context)
    }
}

/// Keep the current roster identity ahead of an older offboarded ID after a merge.
/// Break ties the same way even when the two queries returned IDs in different orders.
pub(super) fn order_ids(ids: &mut [(&IdRow, Source)], found: &Found) {
    ids.sort_by_key(|(row, source)| {
        let offboarded = found
            .get(&(*source, row.external_id.clone()))
            .is_some_and(|x| x.offboarded);
        (
            *source,
            offboarded,
            row.linked_at.as_str(),
            row.external_id.as_str(),
        )
    });
}
