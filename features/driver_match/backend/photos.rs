//! People's photos. A person's is the first a kind of data holds under one of their IDs: their
//! IDs in the directory's order, and for each ID the kinds in the order their
//! data is read. The page, a person's photo and the directory all answer by this one rule.
use super::codes::valid_code;
use super::sources::{self, Identity};
use super::{IdRow, surviving};
use dispatch_core::{Result, db::Store, ensure, manifest::people::Photo};

/// The version of a person's photo, from what their IDs' sources say of them, `described` in
/// their IDs' order.
pub(super) fn version(described: &[&Identity]) -> Option<String> {
    described.iter().find_map(|x| x.photo.clone())
}

/// The photo of `code`'s person. A merged person's code answers for whoever kept their IDs.
pub(super) fn photo_of(store: &Store, dsp: &str, code: &str) -> Result<Option<Photo>> {
    ensure(valid_code(code), "not_found", 404)?;
    let db = store.dsp(dsp)?;
    let code = surviving(&db, code)?;
    let held: Vec<IdRow> = db.query_as("SELECT * FROM person_ids WHERE code=?", [&code])?;
    drop(db);
    let mut ids: Vec<_> = held
        .iter()
        .filter_map(|row| row.source().map(|source| (row, source)))
        .collect();
    let kinds = sources::kinds(store, dsp)?;
    // Only a source with multiple IDs can need roster data to choose a photo.
    let repeated: Vec<_> = kinds
        .iter()
        .copied()
        .filter(|kind| {
            kind.photos.is_some()
                && ids
                    .iter()
                    .filter(|(_, source)| *source == kind.source)
                    .nth(1)
                    .is_some()
        })
        .collect();
    let found = sources::found(&repeated, store, dsp)?;
    super::gather::order_ids(&mut ids, &found);
    for (row, source) in ids {
        for kind in kinds.iter().filter(|kind| kind.source == source) {
            if let Some(photos) = kind.photos
                && let Some(photo) = photos(store, dsp, std::slice::from_ref(&row.external_id))?
            {
                return Ok(Some(photo));
            }
        }
    }
    Ok(None)
}
