//! What the bucket holds a backup of, readable with the key alone: an entry for each backup, a
//! DSP's or Dispatch's own, kept under Dispatch's own (`PLATFORM`) by the name its description has.
//! A description is sealed for its backup's ID, so without the platform's database nothing else
//! says which there are. An entry is kept last as a backup is taken and let go of first as it
//! expires, so each listed is whole.
use super::{PLATFORM, Vault, blocking, seal, take};
use crate::Result;
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// What the bucket keeps the entries as.
const LISTING: &str = "backup_listing";
/// How many entries, or a backup's files, are asked for at once.
pub const AT_ONCE: usize = 8;

/// A backup, as its entry has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub backup: String,
    /// The DSP it's of, or `PLATFORM`, and its name as it was.
    pub dsp: String,
    pub name: String,
    pub taken_at: i64,
    pub size: i64,
    pub holds: Vec<String>,
    /// How long it's kept and by which rule, as its row has it (`history::kept`): what a restored
    /// platform goes on keeping it by.
    pub kept: Value,
}

/// What the entry `object` is sealed for: that entry alone.
fn binding(object: &str) -> String {
    format!("{PLATFORM}\nlisting\n{object}")
}

/// Keeps `listed`'s entry, sealed in `here` on its way.
pub async fn add(vault: &Vault, listed: &Listed, here: &Path) -> Result<()> {
    let object = vault.manifest(&listed.backup);
    let sealed = here.join("listing.sealed");
    let (key, binding, entry, to) = (
        vault.key,
        binding(&object),
        serde_json::to_value(listed)?,
        sealed.clone(),
    );
    blocking(move || seal::seal_json(&key, &binding, &entry, &to)).await?;
    vault.objects.put(PLATFORM, LISTING, &object, &sealed).await
}

/// Lets go of the backup `id`'s entry.
pub async fn remove(vault: &Vault, id: &str) -> Result<()> {
    vault
        .objects
        .delete(PLATFORM, LISTING, &vault.manifest(id))
        .await
}

/// The backup `id`'s entry: `backup_not_found` where the bucket has none.
pub async fn one(vault: &Vault, id: &str) -> Result<Listed> {
    entry(vault, &vault.manifest(id)).await
}

/// Every backup listed, the newest first.
pub async fn all(vault: &Vault) -> Result<Vec<Listed>> {
    let objects = vault.objects.listed(PLATFORM, LISTING).await?;
    let mut listed: Vec<Listed> = stream::iter(objects)
        .map(|object| async move { entry(vault, &object).await })
        .buffer_unordered(AT_ONCE)
        .try_collect()
        .await?;
    listed.sort_by(|a, b| (b.taken_at, &b.backup).cmp(&(a.taken_at, &a.backup)));
    Ok(listed)
}

async fn entry(vault: &Vault, object: &str) -> Result<Listed> {
    let missing = "backup_not_found";
    let entry = take::opened(vault, PLATFORM, LISTING, object, &binding(object), missing).await?;
    Ok(serde_json::from_value(entry)?)
}
