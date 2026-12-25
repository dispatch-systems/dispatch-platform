//! What a backup is of (`Source`), and what a DSP's can hold, as the owner chooses it: the DSP's
//! own data, always; each collector's database and each feature's added databases, by the registry,
//! under their own names; the DSP's saved sign-ins; and its pictures. Each file of the DSP's folder
//! belongs to one of them, and `cache`, what its owners collect again, to none.
use super::PLATFORM;
use crate::{
    Result,
    collection::registry::Provider,
    db::identifier,
    ensure,
    foundation::config::{Config, Environment},
    manifest::registry,
    tenancy::catalog,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// The DSP's own data: its database, settings and the state its features keep. Always held.
pub const DISPATCH: &str = "dispatch";
/// Its saved sign-ins: the credentials of its connections, sealed beside the key they're
/// sealed with. The browsers' signed-in profiles aren't held: a browser in use can't be copied
/// whole, and they sign in again with these.
pub const LOGINS: &str = "logins";
/// The DSP's own database, which every backup holds.
pub const DSP_DATABASE: &str = "data/dispatch.sqlite";
/// The platform's own database and its key, which every backup of Dispatch's own data holds.
pub const PLATFORM_DATABASE: &str = "data/platform/accounts.sqlite";
pub const PLATFORM_KEY: &str = "data/platform/platform.key";
/// The files its features keep that aren't databases, and those kept in the object store.
pub const PICTURES: &str = "pictures";

/// One thing a backup can hold, as the owner sees it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
}

/// What a backup is of: a DSP, by its folder, or Dispatch's own data, by the server's root and its
/// environment.
#[derive(Clone)]
pub enum Source {
    Dsp(PathBuf),
    Platform(PathBuf, Environment),
}
impl Source {
    /// The DSP `of`, or Dispatch's own data (`PLATFORM`), on the server `config` is of.
    pub fn of(config: &Config, of: &str) -> Result<Self> {
        if of == PLATFORM {
            return Ok(Self::Platform(config.root.clone(), config.environment));
        }
        ensure(identifier(of, "dsp_"), "invalid_dsp_id", 400)?;
        Ok(Self::Dsp(config.root.join("dsps").join(of)))
    }
    /// The folder its files' paths are in.
    pub fn folder(&self) -> &Path {
        match self {
            Self::Dsp(folder) | Self::Platform(folder, _) => folder,
        }
    }
    /// What a backup of it can hold: of Dispatch's own data, all of it.
    pub fn items(&self) -> Vec<Item> {
        match self {
            Self::Dsp(folder) => items(folder),
            Self::Platform(..) => vec![Item {
                id: DISPATCH.into(),
                label: "Dispatch".into(),
            }],
        }
    }
    /// Its files one of `held` holds.
    pub fn files(&self, held: &[String]) -> Result<Vec<Found>> {
        match self {
            Self::Dsp(folder) => files(folder, held),
            Self::Platform(root, environment) => platform_files(root, *environment),
        }
    }
    /// The files every backup of it holds: one without them is no backup.
    pub fn always(&self) -> &'static [&'static str] {
        match self {
            Self::Dsp(_) => &[DSP_DATABASE],
            Self::Platform(..) => &[PLATFORM_DATABASE, PLATFORM_KEY],
        }
    }
}

/// Dispatch's own databases and keys: those right in the platform's folder and the environment's.
/// What else is there is this server's alone, as its updater's records and its browsers' runs, or
/// made again, and the DSPs' folders are backed up on their own.
fn platform_files(root: &Path, environment: Environment) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for folder in ["platform", environment.as_str()] {
        let folder = Path::new("data").join(folder);
        for (path, stat) in entries(root, &folder)? {
            let kind = path.extension().and_then(|extension| extension.to_str());
            if held_whole(&path, &stat) && matches!(kind, Some("sqlite" | "key")) {
                found.push(Found {
                    database: kind == Some("sqlite"),
                    path,
                    item: DISPATCH.into(),
                });
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

/// Which item each folder of `data/` belongs to, by the registry: a collector's database is
/// `collector.<id>`, a feature's added database `feature.<name>`.
fn owners() -> BTreeMap<&'static str, (String, String)> {
    let mut owners = BTreeMap::new();
    for provider in Provider::all() {
        owners.insert(
            provider.id(),
            (
                format!("collector.{}", provider.id()),
                provider.collector().label().to_owned(),
            ),
        );
    }
    for feature in registry().features {
        let label = catalog::find(feature.name)
            .map(|found| found.label)
            .unwrap_or(feature.name);
        for keeper in feature.keeps {
            for storage in keeper.storages() {
                owners
                    .entry(storage.id)
                    .or_insert_with(|| (format!("feature.{}", feature.name), label.to_owned()));
            }
        }
    }
    owners
}

/// What a DSP's backup can hold, for the DSP whose folder is `folder`: its own data first,
/// then the databases it has, in the registry's order, then its sign-ins and pictures.
pub fn items(folder: &Path) -> Vec<Item> {
    let data = folder.join("data");
    let mut items = vec![Item {
        id: DISPATCH.into(),
        label: "Dispatch".into(),
    }];
    let mut seen = Vec::new();
    for (folder, (id, label)) in owners() {
        if data.join(folder).is_dir() && !seen.contains(&id) {
            seen.push(id.clone());
            items.push(Item { id, label });
        }
    }
    items.push(Item {
        id: LOGINS.into(),
        label: "Saved logins".into(),
    });
    items.push(Item {
        id: PICTURES.into(),
        label: "Pictures".into(),
    });
    items
}

/// A file of the DSP's folder a backup holds: where it is in the folder, the item it belongs
/// to, and whether it's a database, which is copied as SQLite copies one while it's in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub item: String,
    pub database: bool,
}

/// Every file of the DSP's folder `folder` that one of `held` holds, by its path in the folder:
/// files alone, never a link or a file linked from elsewhere, and none of SQLite's own beside a
/// database, which its copy holds already.
pub fn files(folder: &Path, held: &[String]) -> Result<Vec<Found>> {
    let owners = owners();
    let mut found = Vec::new();
    for area in ["config", "data", "secrets", "state"] {
        walk(folder, Path::new(area), &mut |path| {
            let item = item_of(&owners, path);
            if held.contains(&item) {
                found.push(Found {
                    database: path.extension().is_some_and(|e| e == "sqlite"),
                    path: path.to_owned(),
                    item,
                });
            }
        })?;
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn item_of(owners: &BTreeMap<&'static str, (String, String)>, path: &Path) -> String {
    let parts: Vec<&str> = path.iter().filter_map(|part| part.to_str()).collect();
    match parts.as_slice() {
        ["secrets", ..] => LOGINS.into(),
        ["data", folder, _, ..] => owners
            .get(folder)
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| PICTURES.into()),
        _ => DISPATCH.into(),
    }
}

/// Each file under `relative`, but the browsers' profiles: a folder that isn't there holds none,
/// and one that can't be read fails the backup rather than leave it out.
fn walk(folder: &Path, relative: &Path, each: &mut impl FnMut(&Path)) -> Result<()> {
    if relative == Path::new("state/browsers") {
        return Ok(());
    }
    for (path, stat) in entries(folder, relative)? {
        if stat.is_dir() {
            walk(folder, &path, each)?;
        } else if held_whole(&path, &stat) {
            each(&path);
        }
    }
    Ok(())
}

/// What's right in `relative`, by its path in `folder`: nothing where the folder isn't there.
fn entries(folder: &Path, relative: &Path) -> Result<Vec<(PathBuf, fs::Metadata)>> {
    let entries = match fs::read_dir(folder.join(relative)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str() {
            found.push((relative.join(name), fs::symlink_metadata(entry.path())?));
        }
    }
    Ok(found)
}

/// Whether the file `path` is one a backup copies whole: a file of its own, no link, and none of
/// SQLite's beside a database.
fn held_whole(path: &Path, stat: &fs::Metadata) -> bool {
    let name = path.to_string_lossy();
    stat.is_file()
        && stat.nlink() == 1
        && !name.ends_with("-wal")
        && !name.ends_with("-shm")
        && !name.ends_with("-journal")
        && !name.ends_with(".lock")
}

#[cfg(test)]
#[path = "../tests/backend/contents.rs"]
mod tests;
