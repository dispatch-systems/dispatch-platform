//! Restoring a backup, by an operator on the server while it's stopped, from the bucket and the
//! key alone: Dispatch's own data into a root that has none, or a DSP into the platform there,
//! where it has no folder. Nothing there is written over or deleted: what's in the way is named,
//! for the operator to move aside. Everything is put together in a folder beside (`STAGING`),
//! each file opened and checked against the backup's description and each database checked and
//! brought up to this release as a server starting would, and only then moved into place in one
//! step, so a restore cut short leaves only that folder, which the next one clears. A DSP's row
//! and jobs come right after its folder: cut short between, no server uses it, nor can it be set
//! up as a new one (`Store::restoring`), until the restore is run again.
//!
//! Who was signed in is signed out, as after any restore (`server::operations::restore`). A DSP
//! comes back with its row, its features and its people as its backup has them; on a platform
//! with another key, its people's authenticator apps are sealed again with that platform's.
use super::{
    FILES, PLATFORM, Vault, blocking,
    contents::{self, Source},
    history,
    listing::{self, Listed, Listing},
    seal, take,
};
use crate::{
    Code, Error, Result,
    accounts::reseal_authenticators,
    collection::registry::Provider,
    db::{self, Db, Kind, Store, migrations, n, s},
    foundation::{clock, config::Config, observability::quietly},
    manifest::registry,
    server::{
        operations::{available_space, cancel_jobs, end_access, end_dsp_access},
        startup,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use futures_util::{StreamExt, stream};
use rusqlite::{params_from_iter, types::Value as Sql};
use serde_json::Value;
use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    future::ready,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};

/// Where a restore is put together, in the server's root, so it moves into place in one step.
const STAGING: &str = ".restoring";

/// Why a restore was refused or stopped, as the operator reads it: what's wrong and what to do.
#[derive(Debug)]
pub struct Refusal(pub String);
/// What a restore answers its operator.
pub type Restored<T> = std::result::Result<T, Refusal>;
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
/// What an operator can do something about, by its error's code.
const TOLD: [(Code, &str); 5] = [
    (
        Code::ObjectStoreUnavailable,
        "The bucket didn't answer or refused its token. Check the BACKUPS_R2_ settings and this \
         machine's connection, then run this again.",
    ),
    (
        Code::InvalidBackup,
        "Part of the backup doesn't open or isn't what was backed up. Check that BACKUPS_KEY is \
         the key it was taken with. If it is, restore another backup.",
    ),
    (
        Code::BackupIncomplete,
        "Part of the backup isn't in the bucket. Restore another backup.",
    ),
    (
        Code::BackupNotFound,
        "The bucket has no backup with that ID. `dispatch-backend backups list` shows those it \
         has.",
    ),
    (
        Code::PrivateStoragePermissionsRequired,
        "The server's folder can be opened by others. Make it this user's alone, with `chmod 700` \
         and its path, then run this again.",
    ),
];
impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        if let Some((_, told)) = TOLD.iter().find(|(code, _)| error.is(*code)) {
            return Self((*told).into());
        }
        let cause = std::error::Error::source(&error)
            .map(|cause| format!(" ({cause})"))
            .unwrap_or_default();
        Self(format!(
            "It stopped at {}{cause}.",
            error.code.replace('_', " ")
        ))
    }
}
fn refuse<T>(why: impl Into<String>) -> Restored<T> {
    Err(Refusal(why.into()))
}

/// Prints every backup the bucket holds, Dispatch's own first, then each DSP's by its name, the
/// newest first.
pub async fn list(vault: &Vault) -> Restored<()> {
    let Listing { backups, unread } = listing::all(vault).await?;
    let mut by_name: BTreeMap<(bool, String, String), Vec<Listed>> = BTreeMap::new();
    for listed in backups {
        let key = (
            listed.dsp != PLATFORM,
            listed.name.clone(),
            listed.dsp.clone(),
        );
        by_name.entry(key).or_default().push(listed);
    }
    if by_name.is_empty() {
        println!("The bucket holds no backups.");
    }
    for ((_, name, dsp), backups) in by_name {
        println!("{name} ({dsp})");
        for listed in backups {
            println!("  {}  {}", listed.backup, about(&listed));
        }
    }
    say_unread(unread);
    Ok(())
}

/// Prints how many of the listing's entries don't open, when any don't.
fn say_unread(unread: usize) {
    if unread > 0 {
        println!(
            "Not listed: {unread} whose entries are damaged or were sealed with another \
             BACKUPS_KEY."
        );
    }
}

/// Prints each DSP to restore once Dispatch's own data is, with the newest of the `backups` it has:
/// of the platform's `dsps`, by ID and name, those it `served`, and those whose setup had failed
/// that have one; then those added since it was backed up. A DSP it has no row of, but `known`
/// backups, had been deleted by then.
fn say_next(dsps: &[(String, String, bool)], backups: &[Listed], known: &HashSet<String>) {
    let past: HashSet<&str> = backups
        .iter()
        .filter(|listed| known.contains(&listed.backup))
        .map(|listed| listed.dsp.as_str())
        .chain(dsps.iter().map(|(dsp, ..)| dsp.as_str()))
        .chain([PLATFORM])
        .collect();
    // The newest first, so each by its first.
    let mut newest: BTreeMap<&str, &Listed> = BTreeMap::new();
    for listed in backups {
        newest.entry(&listed.dsp).or_insert(listed);
    }
    let of_dsp =
        |name: &str, listed: &Listed| format!("  {}  {name}, {}", listed.backup, about(listed));
    let mut lines = Vec::new();
    for (dsp, name, served) in dsps {
        match newest.get(dsp.as_str()) {
            Some(listed) => lines.push(of_dsp(name, listed)),
            None if *served => lines.push(format!("  {name} has no backup.")),
            None => {}
        }
    }
    let added = newest.iter().filter(|(dsp, _)| !past.contains(*dsp));
    lines.extend(added.map(|(_, listed)| of_dsp(&listed.name, listed)));
    if !lines.is_empty() {
        println!("Restore each DSP next, from its newest backup:");
    }
    for line in lines {
        println!("{line}");
    }
}

/// Restores the backup `id` on the server `config` is of, whose lock the caller holds.
pub async fn restore(config: &Config, vault: &Vault, id: &str) -> Restored<()> {
    let of = source_of(config, vault, id).await?;
    // As a server starting makes sure of.
    db::private_dir(&config.root)?;
    let staging = config.root.join(STAGING);
    if staging.try_exists().map_err(Error::from)? {
        fs::remove_dir_all(&staging).map_err(Error::from)?;
    }
    let restoring = Restoring {
        config,
        vault,
        id,
        staging: Config {
            root: staging.clone(),
            ..config.clone()
        },
    };
    let restored = if of == PLATFORM {
        restoring.platform().await
    } else {
        restoring.dsp(&of).await
    };
    let _ = fs::remove_dir_all(staging);
    restored
}

/// What the backup `id` is of, as the bucket's listing says: for one taken before there was a
/// listing, as the platform here does.
async fn source_of(config: &Config, vault: &Vault, id: &str) -> Result<String> {
    let unlisted = match listing::one(vault, id).await {
        Ok(listed) => return Ok(listed.dsp),
        Err(error) if error.is(Code::BackupNotFound) => error,
        Err(error) => return Err(error),
    };
    let accounts = config.root.join(contents::PLATFORM_DATABASE);
    if !accounts.is_file() {
        return Err(unlisted);
    }
    history::source(&Db(db::read_only(accounts)?), id)?.ok_or(unlisted)
}

struct Restoring<'a> {
    config: &'a Config,
    vault: &'a Vault,
    id: &'a str,
    /// The server's configuration, with its root the folder the backup is put together in.
    staging: Config,
}
impl Restoring<'_> {
    async fn platform(&self) -> Restored<()> {
        let config = self.config;
        let mut taken = Vec::new();
        for name in ["data", "dsps"] {
            let folder = config.root.join(name);
            if occupied(&folder)? {
                taken.push(folder.display().to_string());
            }
        }
        if !taken.is_empty() {
            return refuse(format!(
                "There's data here already, in {}. Move it aside, then run this again.",
                taken.join(" and ")
            ));
        }
        let source = Source::of(config, PLATFORM)?;
        self.fetched(PLATFORM, &source, &self.staging.root).await?;

        // What the bucket was sent after this backup copied the platform's history.
        let Listing {
            mut backups,
            unread,
        } = listing::all(self.vault).await?;
        let known = history::taken(&Db(db::read_only(
            self.staging.root.join(contents::PLATFORM_DATABASE),
        )?))?;
        let (adopted, broken) = self.unknown(&backups, &known).await?;
        let (staging, root) = (self.staging.clone(), config.root.clone());
        let dsps: Vec<(String, String, bool)> = blocking(move || {
            end_access(&rusqlite::Connection::open(
                staging.root.join(contents::PLATFORM_DATABASE),
            )?)?;
            let store = quietly(|| Store::create(staging.clone()))?;
            cancel_jobs(&store.jobs.0)?;
            for (listed, files) in &adopted {
                history::adopt(&store.platform, listed, files)?;
            }
            let dsps = store.platform.query_as(
                "SELECT id,name,status IN ('active','suspended') FROM dsps ORDER BY name",
                [],
            )?;
            // None has its folder yet, which a server starting needs of these: each is as one
            // whose setup failed until it's restored, so the others can be used meanwhile.
            store.platform.exec(
                "UPDATE dsps SET status='failed' WHERE status IN ('active','suspended')",
                [],
            )?;
            drop(store);
            moved(&staging.root.join("data"), &root.join("data"))?;
            Ok(dsps)
        })
        .await?;
        println!("Restored.");
        say_unread(unread);
        for listed in &broken {
            println!(
                "Part of {}, {} of {}, is missing or damaged: it can't be restored.",
                listed.backup,
                local(listed.taken_at),
                listed.name
            );
        }
        backups.retain(|listed| broken.iter().all(|gone| gone.backup != listed.backup));
        say_next(&dsps, &backups, &known);
        Ok(())
    }

    /// The backups of `listed` the platform's history doesn't know, each with the files it holds;
    /// and those whose description is missing or damaged, which can't be restored either. Any other
    /// failure stops the restore, as the files of one left out would go with an older backup's.
    async fn unknown(
        &self,
        listed: &[Listed],
        known: &HashSet<String>,
    ) -> Result<(Vec<(Listed, Value)>, Vec<Listed>)> {
        let unknown = listed.iter().filter(|b| !known.contains(&b.backup));
        let mut described = stream::iter(unknown)
            .map(async |listed| {
                let described = take::description(self.vault, &listed.dsp, &listed.backup).await;
                (listed.clone(), described)
            })
            .buffer_unordered(listing::AT_ONCE);
        let (mut whole, mut broken) = (Vec::new(), Vec::new());
        while let Some((listed, described)) = described.next().await {
            match described {
                Ok(mut described) => whole.push((listed, described["files"].take())),
                Err(error) if error.is_any(&[Code::InvalidBackup, Code::BackupIncomplete]) => {
                    broken.push(listed);
                }
                Err(error) => return Err(error),
            }
        }
        Ok((whole, broken))
    }

    async fn dsp(&self, dsp: &str) -> Restored<()> {
        let config = self.config;
        // Its key too: opening a platform without one makes it a new one.
        let platform = Source::of(config, PLATFORM)?;
        let missing = platform
            .always()
            .iter()
            .find(|file| !config.root.join(file).is_file());
        if let Some(missing) = missing {
            return refuse(format!(
                "There's no platform in {} to restore a DSP into, as it has no {missing}. Restore \
                 Dispatch's own data first.",
                config.root.display()
            ));
        }
        let source = Source::of(config, dsp)?;
        let folder = source.folder().to_owned();
        if folder.try_exists().map_err(Error::from)? {
            return refuse(format!(
                "The DSP's folder is here already, {}. Move it aside, then run this again.",
                folder.display()
            ));
        }
        let staged = self.staging.root.join("dsps").join(dsp);
        let manifest = self.fetched(dsp, &source, &staged).await?;
        let (config, staging, dsp) = (config.clone(), self.staging.clone(), dsp.to_owned());
        let placed = tokio::task::spawn_blocking(move || {
            placed(&config, staging, &dsp, &manifest, &staged, &folder)
        });
        placed
            .await
            .map_err(|_| Error::new("operation_failed", 500))??;
        println!("Restored.");
        Ok(())
    }

    /// The backup's description, once all it holds of `of` is in the staging folder `to`, whole and
    /// no newer than this release.
    async fn fetched(&self, of: &str, source: &Source, to: &Path) -> Restored<Value> {
        let manifest = take::description(self.vault, of, self.id).await?;
        let row = &manifest["dsp"];
        let environment = self.config.environment.as_str();
        if s(row, "environment") != environment {
            return refuse(format!(
                "This backup is of a server whose DISPATCH_ENVIRONMENT is {}, and here it's \
                 {environment}.",
                s(row, "environment")
            ));
        }
        let ours = self.config.source.version.as_deref();
        if let (Some(theirs), Some(ours)) = (manifest["version"].as_str(), ours)
            && numbers(theirs) > numbers(ours)
        {
            return refuse(format!(
                "This backup was taken by release {theirs}, newer than this one, {ours}. Install \
                 {theirs}, then run this again."
            ));
        }
        let mut files: BTreeMap<PathBuf, &Value> = BTreeMap::new();
        for file in manifest["files"].as_array().into_iter().flatten() {
            let path =
                place(of, s(file, "path")).ok_or_else(|| Error::new("invalid_backup", 400))?;
            // A picture on the server's disk and in the object store both is one file here.
            files.entry(path).or_insert(file);
        }
        if !source
            .always()
            .iter()
            .all(|path| files.contains_key(Path::new(path)))
        {
            return Err(Error::new("backup_incomplete", 502).into());
        }
        let size: i64 = files.values().map(|file| n(file, "size")).sum();
        println!(
            "Restoring {}, taken {}: {} in {} files.",
            s(row, "name"),
            local(db::millis(s(&manifest, "takenAt")).unwrap_or_default()),
            bytes(size),
            files.len()
        );
        let free = available_space(&self.config.root)?;
        if free < size as u64 {
            return refuse(format!(
                "It needs {} and {} has {} free. Make room, then run this again.",
                bytes(size),
                self.config.root.display(),
                bytes(free as i64)
            ));
        }
        // Once one fails no other is begun, but those under way are waited for: a write that
        // outlived the restore would leave its file in the staging folder as that's cleared.
        let failed = Cell::new(false);
        let fetched: Vec<Result<()>> = stream::iter(files.iter().enumerate())
            .take_while(|_| ready(!failed.get()))
            .map(async |(place, (path, file))| {
                let fetched = self.file(of, file, to.join(path), place).await;
                failed.set(failed.get() || fetched.is_err());
                fetched
            })
            .buffer_unordered(listing::AT_ONCE)
            .collect()
            .await;
        fetched.into_iter().collect::<Result<()>>()?;
        let databases: Vec<(PathBuf, Option<Kind>)> = files
            .keys()
            .filter(|path| path.extension().is_some_and(|e| e == "sqlite"))
            .map(|path| (path.clone(), kind(of, path)))
            .collect();
        let root = to.to_owned();
        let newer = blocking(move || {
            for (path, kind) in databases {
                if checked(&root.join(&path), kind)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await?;
        if newer {
            return refuse(
                "This backup was taken by a newer release than this one. Install the newest \
                 release, then run this again.",
            );
        }
        Ok(manifest)
    }

    /// Writes the backup's `file` to `to`, opened, and checked to be what its description says.
    async fn file(&self, of: &str, file: &Value, to: PathBuf, place: usize) -> Result<()> {
        db::private_dir(
            to.parent()
                .ok_or_else(|| Error::new("invalid_backup", 400))?,
        )?;
        let sealed = self.staging.root.join(format!("{place}.sealed"));
        let missing = "backup_incomplete";
        take::fetch(self.vault, of, FILES, s(file, "object"), missing, &sealed).await?;
        let (key, of, sha256, size) = (
            self.vault.key,
            of.to_owned(),
            s(file, "sha256").to_owned(),
            n(file, "size"),
        );
        blocking(move || {
            let mut plain = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(to)?;
            let read = seal::open(&key, &of, &sealed, &mut plain, &sha256)?;
            crate::ensure(read as i64 == size, "invalid_backup", 400)?;
            plain.flush()?;
            plain.sync_all()?;
            Ok(fs::remove_file(sealed)?)
        })
        .await
    }
}

/// Opens the DSP `dsp`, put together at `staged`, as a server of this release starting would, on
/// a platform of its own in `staging`, then brings its row and features into the real one as its
/// folder moves to `folder`.
fn placed(
    config: &Config,
    staging: Config,
    dsp: &str,
    manifest: &Value,
    staged: &Path,
    folder: &Path,
) -> Restored<()> {
    let real = quietly(|| Store::create(config.clone()))?;
    if let Some(why) = held_elsewhere(&real.platform, dsp, &manifest["dsp"])? {
        return refuse(why);
    }
    let from = B64
        .decode(s(manifest, "platformKey"))
        .map_err(|_| Error::new("invalid_backup", 400))?;
    let (row, features) = quietly(|| {
        end_dsp_access(&rusqlite::Connection::open(
            staged.join(contents::DSP_DATABASE),
        )?)?;
        let alone = Store::create(staging.clone())?;
        put(&alone.platform, "dsps", "id", &manifest["dsp"])?;
        for (held, table, key) in [
            ("features", "dsp_features", "dsp_id,feature"),
            ("availability", "feature_availability", "feature"),
        ] {
            for row in manifest[held].as_array().into_iter().flatten() {
                put(&alone.platform, table, key, row)?;
            }
        }
        alone.remake_collectors(dsp)?;
        drop(alone);
        let alone = startup::prepare_storage(staging)?;
        if from != real.key {
            reseal_authenticators(&*alone.dsp(dsp)?, &from, &real.key)?;
        }
        let row = alone
            .platform
            .one("SELECT * FROM dsps WHERE id=?", [dsp])?
            .ok_or_else(|| Error::new("dsp_not_found", 404))?;
        let features = alone
            .platform
            .all("SELECT * FROM dsp_features WHERE dsp_id=?", [dsp])?;
        Ok::<_, Error>((row, features))
    })?;
    // Its folder, its row and its jobs can't come in one step. Until all have, the DSP is as one
    // whose setup failed, which no server uses, and noted as being restored, which only another
    // restore goes on with: cut short, it's run again.
    const COMING: &str = "failed";
    let restoring = real.restoring(dsp)?;
    let unfinished = restoring.try_exists().map_err(Error::from)?;
    db::private_file(&restoring, true)?;
    synced(&restoring)?;
    let status = s(&row, "status").to_owned();
    let had: Option<(String,)> = real
        .platform
        .one_as("SELECT status FROM dsps WHERE id=?", [dsp])?;
    let set_status = |status: &str| {
        real.platform
            .exec("UPDATE dsps SET status=? WHERE id=?", [status, dsp])
    };
    set_status(COMING)?;
    let brought = real.platform.transaction(|| {
        // Past what any page open on it has seen, so each reads it anew.
        let seen: Option<(i64,)> = real
            .platform
            .one_as("SELECT revision FROM dsps WHERE id=?", [dsp])?;
        let mut row = row;
        row["revision"] = (n(&row, "revision").max(seen.map_or(0, |(seen,)| seen)) + 1).into();
        row["status"] = COMING.into();
        put(&real.platform, "dsps", "id", &row)?;
        real.platform
            .exec("DELETE FROM dsp_features WHERE dsp_id=?", [dsp])?;
        for feature in &features {
            put(&real.platform, "dsp_features", "dsp_id,feature", feature)?;
        }
        moved(staged, folder)?;
        let owner = real.feature_owner(dsp)?;
        for restored in registry()
            .features
            .iter()
            .filter(|feature| feature.belongs_to(owner.as_deref()))
            .filter_map(|feature| feature.deleting.restored)
        {
            restored(&real, dsp)?;
        }
        Ok(())
    });
    if brought.is_err() {
        if folder.try_exists().map_err(Error::from)? {
            moved(folder, staged)?;
        }
        if let Some((status,)) = had {
            set_status(&status)?;
        }
    } else {
        // Its jobs are in a database of their own, and what waited was for the DSP as it was: only
        // now that it won't go back to that.
        real.cancel_dsp(dsp)?;
        set_status(&status)?;
    }
    // Refused, it's as it was: still unfinished when an earlier restore was cut short.
    if brought.is_ok() || !unfinished {
        fs::remove_file(restoring).map_err(Error::from)?;
    }
    Ok(brought?)
}

/// Why the DSP `dsp` can't come back to `platform` with the row `row` its backup has, if it can't:
/// it's still being deleted, or another DSP has what only one may.
fn held_elsewhere(platform: &Db, dsp: &str, row: &Value) -> Result<Option<String>> {
    if platform.count("SELECT count(*) FROM dsp_deletions WHERE dsp_id=?", [dsp])? > 0 {
        return Ok(Some(
            "This DSP is still being deleted. Start the server, wait 15 minutes for it to finish, \
             stop it, then run this again."
                .into(),
        ));
    }
    let other: Option<(String,)> = platform.one_as(
        "SELECT name FROM dsps WHERE id<>?1 AND (code=?2 OR custom_id=?3 OR (permanent=1 AND ?4))",
        rusqlite::params![
            dsp,
            row["code"].as_str(),
            row["custom_id"].as_str(),
            n(row, "permanent") == 1
        ],
    )?;
    Ok(other.map(|(name,)| {
        format!(
            "{name} has this DSP's short code, its custom ID or its place as the permanent DSP. \
             Change {name}'s, then run this again."
        )
    }))
}

/// Writes `row`, as JSON reads one, into `table`, in place of the one with its `key`: the columns
/// the table has, those the row doesn't name at their defaults.
fn put(db: &Db, table: &str, key: &str, row: &Value) -> Result<()> {
    let known: Vec<(String,)> = db.query_as("SELECT name FROM pragma_table_info(?)", [table])?;
    let (mut columns, mut values) = (Vec::new(), Vec::new());
    for (name, value) in row.as_object().into_iter().flatten() {
        if known.iter().any(|(column,)| column == name) {
            columns.push(name.as_str());
            values.push(match value {
                Value::Null => Sql::Null,
                Value::String(text) => Sql::Text(text.clone()),
                value => match value.as_i64() {
                    Some(number) => Sql::Integer(number),
                    None => value.as_f64().map_or(Sql::Null, Sql::Real),
                },
            });
        }
    }
    let marks = vec!["?"; columns.len()].join(",");
    let set: Vec<String> = columns
        .iter()
        .map(|column| format!("{column}=excluded.{column}"))
        .collect();
    db.exec(
        &format!(
            "INSERT INTO {table}({}) VALUES ({marks}) ON CONFLICT({key}) DO UPDATE SET {}",
            columns.join(","),
            set.join(",")
        ),
        params_from_iter(values),
    )?;
    Ok(())
}

/// Where the file a backup of `of` holds at `path` goes, in its source's folder: none for a path
/// no backup holds. A picture kept in the object store goes with those on the server's disk, from
/// where upkeep copies it there again.
fn place(of: &str, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let parts: Vec<&str> = path
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        ["data", _, _] if of == PLATFORM => Some(path.into()),
        _ if of == PLATFORM => None,
        ["objects", owner, sha256] => {
            Some(Path::new("data").join(owner).join("files").join(sha256))
        }
        ["config" | "data" | "secrets" | "state", _, ..] => Some(path.into()),
        _ => None,
    }
}

/// The kind of database `path` is of `of`'s: none for one nothing here opens any more.
fn kind(of: &str, path: &Path) -> Option<Kind> {
    if of == PLATFORM {
        return match path.file_name()?.to_str()? {
            "accounts.sqlite" => Some(Kind::PLATFORM),
            "jobs.sqlite" => Some(Kind::JOBS),
            _ => None,
        };
    }
    if path == Path::new(contents::DSP_DATABASE) {
        return Some(Kind::DSP);
    }
    let folder = path.parent()?.file_name()?.to_str()?;
    Provider::all().find_map(|provider| {
        if provider.id() == folder {
            return Some(provider.collector().database());
        }
        provider
            .added_storages()
            .find(|storage| storage.id == folder)
            .map(|storage| storage.kind)
    })
}

/// Whether a newer release than this one migrated the database `path`, once SQLite finds all of it
/// sound.
fn checked(path: &Path, kind: Option<Kind>) -> Result<bool> {
    let database = Db(db::read_only(path)?);
    let found: String = database
        .0
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    crate::ensure(found == "ok", "invalid_backup", 400)?;
    kind.map_or(Ok(false), |kind| migrations::newer(&database, kind))
}

/// Whether anything is at `path`, but a folder with nothing in it.
fn occupied(path: &Path) -> Result<bool> {
    match fs::read_dir(path) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotADirectory => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Moves `from` to `to` in one step, for good once this answers.
fn moved(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to)?;
    synced(from)?;
    synced(to)
}

/// Has the disk keep whether `path` is there, as it is now.
fn synced(path: &Path) -> Result<()> {
    if let Some(folder) = path.parent() {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

/// When `listed` was taken, its size, and that it leaves out pictures or logins when it does.
fn about(listed: &Listed) -> String {
    let held: HashSet<&str> = listed.holds.iter().map(String::as_str).collect();
    let mut about = format!("{}, {}", local(listed.taken_at), bytes(listed.size));
    if listed.dsp != PLATFORM {
        for (item, words) in [
            (contents::PICTURES, "without pictures"),
            (contents::LOGINS, "without saved logins"),
        ] {
            if !held.contains(item) {
                about += &format!(", {words}");
            }
        }
    }
    about
}

/// `at`, as this server's clock shows it.
fn local(at: i64) -> String {
    clock::local(&clock::server(), at)
        .strftime("%Y-%m-%d %-I:%M %p")
        .to_string()
}

fn bytes(size: i64) -> String {
    match size as f64 / 1e6 {
        megabytes if megabytes >= 1000.0 => format!("{:.1} GB", megabytes / 1000.0),
        megabytes => format!("{megabytes:.1} MB"),
    }
}

/// A release's version, `0.0.74`, as numbers to compare.
fn numbers(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}
