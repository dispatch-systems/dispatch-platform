//! Taking one backup, of a DSP or of Dispatch's own data: each file it holds copied aside, a
//! database as SQLite copies one while it's in use, then sealed; sent unless a file holding the
//! same is kept already, and read back once sent to check it opens as it was; then the pictures the
//! DSP keeps in the object store, the same way; then the backup's description, which names each
//! file, what it belongs to and what it's kept as, with the DSP as the platform knows it and the
//! release that took it, which is all a restore needs beside the bucket and the key; then its entry
//! in the listing of them all (`listing`).
use super::{
    FILES, MANIFESTS, PLATFORM, Vault, blocking,
    contents::{self, Source},
    listing::{self, Listed},
    seal,
};
use crate::{
    Changes, Error, Result, State,
    db::{
        self, at, now,
        objects::{Fetched, Objects},
    },
    ensure,
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The description a backup's files are kept under, as it's written.
pub const FORMAT: i64 = 1;

/// A backup to take: of which DSP, or Dispatch's own data (`PLATFORM`), and what it leaves out.
pub struct Asked {
    pub id: String,
    pub dsp: String,
    pub skipped: Vec<String>,
    /// What the DSP's backups' files are named for.
    pub generation: String,
}

/// What a backup took: each file, and how many bytes they hold together.
pub struct Taken {
    pub files: Vec<Value>,
    pub size: i64,
}

/// Where a backup's files are copied and sealed on their way, emptied when it ends.
pub fn staging(state: &State) -> PathBuf {
    state.config.environment_root().join("backups")
}

/// Takes the backup `asked` for, noting each file it sends as it's sent, so a backup that stops
/// part way, by failing or by the server stopping, lets go of them when it expires.
pub async fn take(state: &Arc<State>, vault: &Vault, asked: &Asked) -> Result<Taken> {
    let source = Source::of(&state.config, &asked.dsp)?;
    let (dsp, id) = (asked.dsp.clone(), asked.id.clone());
    let (row, features, availability, sizes, kept) = state
        .write(Changes::Nothing, move |db| {
            let row = if dsp == PLATFORM {
                json!({"id": PLATFORM, "name": "Dispatch", "environment": db.config.environment})
            } else {
                db.platform
                    .one("SELECT * FROM dsps WHERE id=?", [&dsp])?
                    .ok_or_else(|| Error::new("dsp_not_found", 404))?
            };
            let features = db.platform.all(
                "SELECT * FROM dsp_features WHERE dsp_id=? ORDER BY feature",
                [&dsp],
            )?;
            Ok((
                row,
                features,
                db.platform
                    .all("SELECT * FROM feature_availability ORDER BY feature", [])?,
                super::history::sizes(&db.platform, &dsp)?,
                super::history::kept(&db.platform, &id)?,
            ))
        })
        .await?;
    let name = row["name"].as_str().unwrap_or_default().to_owned();
    let held: Vec<String> = source
        .items()
        .into_iter()
        .map(|item| item.id)
        .filter(|id| !asked.skipped.contains(id))
        .collect();
    let here = db::private_dir(&staging(state).join(&asked.id))?;
    let taken = async {
        let holds = Holds {
            source: &source,
            items: &held,
            sizes,
        };
        let files = send(state, vault, asked, holds, &here).await?;
        let taken_at = now();
        let manifest = json!({
            "format": FORMAT,
            "backup": asked.id,
            "dsp": row,
            "features": features,
            // What each feature was by default, by which a DSP without a row of its own for one
            // had it.
            "availability": availability,
            "release": state.config.release,
            "version": state.config.source.version,
            "generation": asked.generation,
            // What its people's authenticator apps are sealed with, which a platform started over
            // doesn't have.
            "platformKey": B64.encode(&state.key),
            "takenAt": at(taken_at),
            "holds": held,
            "files": files,
        });
        describe(vault, &asked.dsp, &asked.id, &manifest, &here).await?;
        let size = files
            .iter()
            .map(|file| file["size"].as_i64().unwrap_or(0))
            .sum();
        // Listed once all of it is there, so what's listed is whole.
        let listed = Listed {
            backup: asked.id.clone(),
            dsp: asked.dsp.clone(),
            name,
            taken_at,
            size,
            holds: held.clone(),
            kept,
        };
        listing::add(vault, &listed, &here).await?;
        Ok::<_, Error>(Taken { files, size })
    }
    .await;
    let _ = fs::remove_dir_all(&here);
    taken
}

/// What a backup holds: what it's of, the items of it it holds, and how many bytes each file
/// its earlier backups hold holds, by what it's kept as.
struct Holds<'a> {
    source: &'a Source,
    items: &'a [String],
    sizes: HashMap<String, i64>,
}

/// A file copied aside, still to be sealed and sent: where it is in its source's folder, and what
/// it belongs to.
struct Copied {
    path: PathBuf,
    item: String,
    plain: PathBuf,
}

/// Copies the source's files aside: its databases, each as it is at one moment, with the files
/// beside them found both before and after those are copied, so a file a database names is there
/// whether it was added or let go of as they were.
async fn copied(source: &Source, held: &[String], here: &Path) -> Result<Vec<Copied>> {
    let (source, held, here) = (source.clone(), held.to_vec(), here.to_owned());
    blocking(move || {
        let mut copied: Vec<Copied> = Vec::new();
        let mut made = 0;
        let mut copy_each = |found: Vec<contents::Found>| -> Result<()> {
            for file in found {
                let plain = here.join(format!("{made}"));
                made += 1;
                let from = source.folder().join(&file.path);
                if file.database {
                    copy_database(&from, &plain)?;
                } else {
                    match fs::copy(&from, &plain) {
                        Ok(_) => {}
                        // Let go of since it was found: found before or after the databases as
                        // it was, or none of theirs.
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(error.into()),
                    }
                }
                // Found again after the databases are copied: as it is now, beside them, rather
                // than as it was before.
                if let Some(at) = copied.iter().position(|done| done.path == file.path) {
                    fs::remove_file(&copied.remove(at).plain)?;
                }
                copied.push(Copied {
                    path: file.path,
                    item: file.item,
                    plain,
                });
            }
            Ok(())
        };
        let found = |databases: bool| -> Result<Vec<contents::Found>> {
            Ok(source
                .files(&held)?
                .into_iter()
                .filter(|file| file.database == databases)
                .collect())
        };
        copy_each(found(false)?)?;
        copy_each(found(true)?)?;
        copy_each(found(false)?)?;
        ensure(
            source
                .always()
                .iter()
                .all(|path| copied.iter().any(|file| file.path == Path::new(path))),
            "backup_incomplete",
            500,
        )?;
        Ok(copied)
    })
    .await
}

/// A backup on its way: where it's going, what it has sent, and what its files describe.
struct Sending<'a> {
    state: &'a Arc<State>,
    vault: &'a Vault,
    asked: &'a Asked,
    here: &'a Path,
    /// How many bytes each file the bucket keeps holds, where that's known.
    sizes: HashMap<String, i64>,
    /// The files the bucket keeps already, by what they're kept as.
    kept: HashSet<String>,
    files: Vec<Value>,
    /// The pictures it holds already, by their owners and SHA-256s.
    pictures: HashSet<(String, String)>,
}
impl Sending<'_> {
    /// Seals the file copied aside and sends it, unless the bucket keeps one holding the same.
    async fn file(&mut self, file: Copied) -> Result<()> {
        let sealed = file.plain.with_extension("sealed");
        let (sha256, size) = {
            let (plain, sealed, key, dsp) = (
                file.plain.clone(),
                sealed.clone(),
                self.vault.key,
                self.asked.dsp.clone(),
            );
            blocking(move || {
                let sealed = seal::seal(&key, &dsp, &plain, &sealed);
                fs::remove_file(&plain)?;
                sealed
            })
            .await?
        };
        let object = self.vault.file(&self.asked.generation, &sha256);
        if !self.kept.contains(&object) {
            uploading(self.state, &self.asked.id, &object).await?;
            sent(
                self.vault,
                &self.asked.dsp,
                &object,
                &sealed,
                &sha256,
                self.here,
            )
            .await?;
            self.kept.insert(object.clone());
        }
        fs::remove_file(&sealed)?;
        self.files.push(json!({
            "path": file.path.to_string_lossy(),
            "item": file.item,
            "sha256": sha256,
            "size": size,
            "object": object,
        }));
        Ok(())
    }

    /// The pictures the DSP keeps in the object store, each it doesn't hold yet sent: those let go
    /// of since they were listed are left out `before` its databases are copied, which then name
    /// none of them, and fail it after, when they may.
    async fn pictures(&mut self, pictures: &Objects, before: bool) -> Result<()> {
        let dsp = self.asked.dsp.clone();
        for (owner, sha256) in pictures.kept(&dsp).await? {
            if !self.pictures.insert((owner.clone(), sha256.clone())) {
                continue;
            }
            let object = self.vault.file(&self.asked.generation, &sha256);
            // One kept by a backup that never ended is of no size known: it's sent again.
            let known = self.sizes.get(&object).copied();
            let size = if let Some(size) = known.filter(|_| self.kept.contains(&object)) {
                size as u64
            } else {
                let plain = self.here.join("picture");
                let sealed = self.here.join("picture.sealed");
                let Some(fetched) = pictures.get(&dsp, &owner, &sha256).await? else {
                    if before {
                        continue;
                    }
                    return Err(Error::new("backup_incomplete", 502));
                };
                written(fetched, &plain).await?;
                let (key, binding, from, to) =
                    (self.vault.key, dsp.clone(), plain.clone(), sealed.clone());
                let (read, size) = blocking(move || seal::seal(&key, &binding, &from, &to)).await?;
                fs::remove_file(&plain)?;
                // A picture is kept by the SHA-256 of what it holds: one that came down otherwise
                // isn't the picture.
                if read != sha256 {
                    fs::remove_file(&sealed)?;
                    return Err(Error::new("object_store_mismatch", 502));
                }
                uploading(self.state, &self.asked.id, &object).await?;
                sent(self.vault, &dsp, &object, &sealed, &sha256, self.here).await?;
                fs::remove_file(&sealed)?;
                self.kept.insert(object.clone());
                self.sizes.insert(object.clone(), size as i64);
                size
            };
            self.files.push(json!({
                "path": format!("objects/{owner}/{sha256}"),
                "item": contents::PICTURES,
                "sha256": sha256,
                "size": size,
                "object": object,
            }));
        }
        Ok(())
    }
}

async fn send(
    state: &Arc<State>,
    vault: &Vault,
    asked: &Asked,
    holds: Holds<'_>,
    here: &Path,
) -> Result<Vec<Value>> {
    let kept = vault
        .objects
        .listed(&asked.dsp, FILES)
        .await?
        .into_iter()
        .collect();
    let mut sending = Sending {
        state,
        vault,
        asked,
        here,
        sizes: holds.sizes,
        kept,
        files: Vec::new(),
        pictures: HashSet::new(),
    };
    // The pictures a DSP keeps elsewhere, both before and after its databases are copied, as the
    // files beside them are.
    let pictures = state
        .objects
        .as_ref()
        .filter(|_| holds.items.iter().any(|item| item == contents::PICTURES));
    if let Some(pictures) = pictures {
        sending.pictures(pictures, true).await?;
    }
    for file in copied(holds.source, holds.items, here).await? {
        sending.file(file).await?;
    }
    if let Some(pictures) = pictures {
        sending.pictures(pictures, false).await?;
    }
    Ok(sending.files)
}

/// Copies the database `from` to `to` as SQLite copies one while it's written to, all of it as it
/// was at one moment.
fn copy_database(from: &Path, to: &Path) -> Result<()> {
    let source = db::read_only(from)?;
    source.busy_timeout(Duration::from_secs(30))?;
    source.execute("VACUUM INTO ?", [to.to_string_lossy().as_ref()])?;
    Ok(())
}

/// Notes that the backup `id` is sending `object`, before it's sent, so whatever ends the backup,
/// it's let go of once the backup expires.
async fn uploading(state: &Arc<State>, id: &str, object: &str) -> Result<()> {
    let (id, object) = (id.to_owned(), object.to_owned());
    state
        .write(Changes::Nothing, move |db| {
            super::history::uploading(&db.platform, &id, &object)
        })
        .await
}

/// Sends the sealed file `sealed` as `object`, then reads it back to check it opens as what has
/// the SHA-256 `sha256`.
async fn sent(
    vault: &Vault,
    dsp: &str,
    object: &str,
    sealed: &Path,
    sha256: &str,
    here: &Path,
) -> Result<()> {
    vault.objects.put(dsp, FILES, object, sealed).await?;
    let back = here.join("back.sealed");
    fetch(vault, dsp, FILES, object, "backup_not_kept", &back).await?;
    let (key, dsp, sha256, from) = (vault.key, dsp.to_owned(), sha256.to_owned(), back.clone());
    blocking(move || seal::open(&key, &dsp, &from, &mut std::io::sink(), &sha256).map(drop))
        .await?;
    fs::remove_file(back)?;
    Ok(())
}

/// Keeps the backup's description, and reads it back to check it opens.
async fn describe(vault: &Vault, dsp: &str, id: &str, manifest: &Value, here: &Path) -> Result<()> {
    let sealed = here.join("manifest.sealed");
    {
        let (key, binding, manifest, to) = (
            vault.key,
            Vault::described(dsp, id),
            manifest.clone(),
            sealed.clone(),
        );
        blocking(move || seal::seal_json(&key, &binding, &manifest, &to)).await?;
    }
    let object = vault.manifest(id);
    vault.objects.put(dsp, MANIFESTS, &object, &sealed).await?;
    let back = here.join("manifest.back");
    fetch(vault, dsp, MANIFESTS, &object, "backup_not_kept", &back).await?;
    let (key, binding) = (vault.key, Vault::described(dsp, id));
    let read = blocking(move || seal::open_json(&key, &binding, &back)).await?;
    crate::ensure(&read == manifest, "backup_not_kept", 502)
}

/// The description of the DSP's backup `id`, opened: this backup's, in the format this release
/// reads.
pub async fn description(vault: &Vault, dsp: &str, id: &str) -> Result<Value> {
    let object = vault.manifest(id);
    let manifest = opened(
        vault,
        dsp,
        MANIFESTS,
        &object,
        &Vault::described(dsp, id),
        "backup_incomplete",
    )
    .await?;
    ensure(
        manifest["format"] == FORMAT && manifest["backup"] == id && manifest["dsp"]["id"] == dsp,
        "invalid_backup",
        502,
    )?;
    Ok(manifest)
}

/// The JSON the bucket's `object`, kept as `kind`, holds sealed for `binding`: `missing` when the
/// bucket hasn't it.
pub async fn opened(
    vault: &Vault,
    dsp: &str,
    kind: &str,
    object: &str,
    binding: &str,
    missing: &'static str,
) -> Result<Value> {
    let mut fetched = vault
        .objects
        .get(dsp, kind, object)
        .await?
        .ok_or_else(|| Error::new(missing, 502))?;
    let mut sealed = Vec::new();
    while let Some(chunk) = fetched.chunks.next().await {
        sealed.extend(chunk.map_err(|_| Error::new("object_store_unavailable", 503))?);
    }
    let (key, binding) = (vault.key, binding.to_owned());
    blocking(move || seal::read_json(&key, &binding, sealed.as_slice())).await
}

/// Writes the bucket's `object`, kept as `kind`, to `to`: `missing` when the bucket hasn't it.
pub(super) async fn fetch(
    vault: &Vault,
    dsp: &str,
    kind: &str,
    object: &str,
    missing: &'static str,
    to: &Path,
) -> Result<()> {
    let fetched = vault
        .objects
        .get(dsp, kind, object)
        .await?
        .ok_or_else(|| Error::new(missing, 502))?;
    written(fetched, to).await
}

/// Writes what came down to `to`.
async fn written(mut fetched: Fetched, to: &Path) -> Result<()> {
    let mut file = File::create(to)?;
    while let Some(chunk) = fetched.chunks.next().await {
        file.write_all(&chunk.map_err(|_| Error::new("object_store_unavailable", 503))?)?;
    }
    file.sync_all()?;
    Ok(())
}
