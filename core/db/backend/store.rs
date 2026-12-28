use super::{
    Db, Kind, identifier, key_file, migrations, private_dir, private_file, private_file_there,
};
use crate::{Result, ensure, foundation::config::Config};
use std::path::{Path, PathBuf};

/// The DSP folder an owner keeps files in that it can collect again, which backups leave out.
pub const CACHE: &str = "cache";
/// The environment folder the map's public house numbers are installed in, gigabytes anyone can
/// build or download again, which backups leave out.
pub const HOUSE_NUMBERS: &str = "house-numbers";
/// How many of the DSPs' databases a store keeps open once nothing leases them: every one of a
/// DSP's, so work that reads them all, as who everyone is, opens none twice.
const OPEN_DATABASES: usize = 12;
/// What those may cache of their pages in all, in kibibytes, as their kinds declare: a DSP's
/// route data with the rest of its databases, and not every DSP's at once.
const OPEN_CACHE_KIB: i64 = 64 * 1024;
/// A connection to one of a DSP's databases. Every lease of the same file within one store's
/// work shares its connection, as the platform's database is shared, so work that reaches a
/// DSP's database twice sees, and joins, the same transaction.
pub struct DspLease<'a> {
    db: std::rc::Rc<Db>,
    // Dropped after `db`, so what this lease let go of can be closed.
    _trim: Trim<'a>,
}
impl std::ops::Deref for DspLease<'_> {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

/// Trims the store's open databases again as a lease ends: until then its own couldn't be closed.
struct Trim<'a>(&'a DspCache);
impl Drop for Trim<'_> {
    fn drop(&mut self) {
        self.0.trim();
    }
}

/// One of a DSP's databases a store has open.
struct Open {
    path: String,
    kind: Kind,
    db: std::rc::Rc<Db>,
    /// What it was found to be since it was opened, once it has been.
    found: Option<String>,
}
/// The DSP databases a store has open, each shared by every lease of it.
struct DspCache(std::cell::RefCell<Vec<Open>>);
// SAFETY: the counted connections are reached only through the store, which is not `Sync`,
// and through leases that borrow it and are not `Send`. A store moves to another thread only
// once no lease borrows it, so every count moves with it and none is ever touched from two
// threads.
unsafe impl Send for DspCache {}
impl DspCache {
    /// The connection open to `path` and found to be `identity`, now the most recently used.
    fn found(&self, path: &str, identity: &str) -> Option<std::rc::Rc<Db>> {
        let mut cache = self.0.borrow_mut();
        let index = cache
            .iter()
            .position(|open| open.path == path && open.found.as_deref() == Some(identity))?;
        let open = cache.remove(index);
        let db = open.db.clone();
        cache.push(open);
        Some(db)
    }
    /// Notes the connection open to `path` as found to be `identity`.
    fn find(&self, path: &str, identity: &str) {
        if let Some(open) = self
            .0
            .borrow_mut()
            .iter_mut()
            .find(|open| open.path == path)
        {
            open.found = Some(identity.to_owned());
        }
    }
    /// Closes the least recently used until `OPEN_DATABASES` and `OPEN_CACHE_KIB` hold, but
    /// never one still leased: work reaching it again would open a second connection, which
    /// can't see the first's transaction and waits for it to end.
    fn trim(&self) {
        let mut cache = self.0.borrow_mut();
        while cache.len() > OPEN_DATABASES
            || cache.iter().map(|open| open.kind.cache_kib()).sum::<i64>() > OPEN_CACHE_KIB
        {
            let idle = |open: &Open| std::rc::Rc::strong_count(&open.db) == 1;
            let Some(oldest) = cache.iter().position(idle) else {
                break;
            };
            cache.remove(oldest);
        }
    }
}

pub struct Store {
    pub config: Config,
    pub platform: Db,
    pub jobs: Db,
    pub key: Vec<u8>,
    dsp_cache: DspCache,
    // Set when this work queued mail; the state wakes the mailer once the work is done.
    mail_queued: std::cell::Cell<bool>,
    // Set when this work moved when schedules next run; the state wakes the scheduler once
    // the work is done.
    schedules_moved: std::cell::Cell<bool>,
    // Set when this work moved when live readers read; the state wakes them once the work is
    // done.
    readers_moved: std::cell::Cell<bool>,
}
impl Store {
    /// Creates private storage and opens the platform and jobs databases at this binary's
    /// schema. Domain upgrades belong to `server::startup::prepare_storage`.
    pub fn create(config: Config) -> Result<Self> {
        private_dir(&config.root)?;
        private_dir(&config.root.join("config"))?;
        private_dir(&config.root.join("data"))?;
        private_dir(&config.platform())?;
        private_dir(&config.environment_root())?;
        private_dir(&config.root.join("dsps"))?;
        let key = key_file(&config.platform().join("platform.key"))?;
        Ok(Self {
            platform: Db::create(
                &config.platform().join("accounts.sqlite"),
                Kind::PLATFORM,
                "",
            )?,
            jobs: Db::create(
                &config.environment_root().join("jobs.sqlite"),
                Kind::JOBS,
                "",
            )?,
            config,
            key,
            dsp_cache: DspCache(std::cell::RefCell::new(Vec::new())),
            mail_queued: std::cell::Cell::new(false),
            schedules_moved: std::cell::Cell::new(false),
            readers_moved: std::cell::Cell::new(false),
        })
    }
    /// Opens existing storage without migrations or startup carry-over, as pool work needs.
    pub fn open(config: Config, key: Vec<u8>) -> Result<Self> {
        Ok(Self {
            platform: Db::open(&config.platform().join("accounts.sqlite"), Kind::PLATFORM)?,
            jobs: Db::open(&config.environment_root().join("jobs.sqlite"), Kind::JOBS)?,
            config,
            key,
            dsp_cache: DspCache(std::cell::RefCell::new(Vec::new())),
            mail_queued: std::cell::Cell::new(false),
            schedules_moved: std::cell::Cell::new(false),
            readers_moved: std::cell::Cell::new(false),
        })
    }
    /// Records that this work queued mail for delivery.
    pub fn mail_queued(&self) {
        self.mail_queued.set(true);
    }
    /// Whether the work since the last call queued mail.
    pub fn take_mail_queued(&self) -> bool {
        self.mail_queued.replace(false)
    }
    /// Records that this work moved when a DSP's schedules next run, as retiming them does.
    pub fn schedules_moved(&self) {
        self.schedules_moved.set(true);
    }
    /// Whether the work since the last call moved when schedules next run.
    pub fn take_schedules_moved(&self) -> bool {
        self.schedules_moved.replace(false)
    }
    /// Records that this work may have moved when a DSP's live readers read: it switched a
    /// feature, saved settings a reader's window comes from, or left a connection to its owner.
    pub fn readers_moved(&self) {
        self.readers_moved.set(true);
    }
    /// Whether the work since the last call may have moved when live readers read.
    pub fn take_readers_moved(&self) -> bool {
        self.readers_moved.replace(false)
    }
    /// One of a DSP's folders: `data`, `config`, `state`, `secrets`, or `cache`, where an
    /// owner keeps files it can collect again. Backups leave `cache` out, and it goes with
    /// the DSP's folder. Only provisioning makes the DSP's folder, so nothing makes it again
    /// once the DSP is deleted.
    pub fn area(&self, dsp: &str, area: &str) -> Result<PathBuf> {
        ensure(
            ["data", "config", "state", "secrets", CACHE].contains(&area),
            "invalid_area",
            400,
        )?;
        let root = self.dsp_folder(dsp)?;
        ensure(root.is_dir(), "dsp_not_found", 404)?;
        private_dir(&root.join(area))
    }
    /// Where the DSP's folder is, whether or not it's there.
    pub fn dsp_folder(&self, dsp: &str) -> Result<PathBuf> {
        ensure(identifier(dsp, "dsp_"), "invalid_dsp_id", 400)?;
        Ok(self.config.root.join("dsps").join(dsp))
    }
    /// The file beside the DSP's folder that says a backup of it is being restored: there from
    /// before anything of the DSP changes until all of it is back.
    pub fn restoring(&self, dsp: &str) -> Result<PathBuf> {
        Ok(self.dsp_folder(dsp)?.with_extension("restoring"))
    }
    pub fn dsp(&self, id: &str) -> Result<DspLease<'_>> {
        let file = Path::new("dispatch.sqlite");
        self.verified_database(id, file, Kind::DSP, "dispatch", |db| {
            migrations::verify_dsp_identity(db, id)
        })
    }
    fn dsp_unverified(&self, id: &str) -> Result<DspLease<'_>> {
        let path = self.area(id, "data")?.join("dispatch.sqlite");
        self.cached_database(&path, Kind::DSP)
    }
    /// Migrates existing DSP storage, adopting a legacy identity only with its migration.
    pub(crate) fn migrate_dsp(&self, id: &str) -> Result<()> {
        migrations::migrate_dsp(
            &*self.dsp_unverified(id)?,
            id,
            self.feature_owner(id)?.as_deref(),
        )
    }
    /// The database `file` in the DSP's data, which `belongs` finds to be that DSP's `identity`:
    /// the provider, and the storage where one has several, that `belongs` asks it for. Its
    /// folders, the file and what it is are checked as it's opened; a connection already open
    /// and found to be that identity is leased again while the DSP's folder and the file are
    /// there as they were, and anything else, another identity asked of it too, is checked in
    /// full again.
    pub(crate) fn verified_database(
        &self,
        id: &str,
        file: &Path,
        kind: Kind,
        identity: &str,
        belongs: impl FnOnce(&Db) -> Result<()>,
    ) -> Result<DspLease<'_>> {
        let root = self.dsp_folder(id)?;
        ensure(root.is_dir(), "dsp_not_found", 404)?;
        let path = root.join("data").join(file);
        let key = path.to_string_lossy();
        if let Some(db) = self.dsp_cache.found(&key, identity)
            && private_file_there(&path)
        {
            return Ok(DspLease {
                db,
                _trim: Trim(&self.dsp_cache),
            });
        }
        let db = self.cached_database(&self.area(id, "data")?.join(file), kind)?;
        belongs(&db)?;
        self.dsp_cache.find(&key, identity);
        Ok(db)
    }
    /// The database at `path`, its folders and the file checked, whoever's it is.
    fn cached_database(&self, path: &Path, kind: Kind) -> Result<DspLease<'_>> {
        private_file(path, false)?;
        ensure(path.is_file(), "storage_file_missing", 503)?;
        let id = path.to_string_lossy();
        let mut cache = self.dsp_cache.0.borrow_mut();
        let db = match cache.iter().position(|open| open.path == id) {
            Some(index) => cache.remove(index).db,
            None => std::rc::Rc::new(Db::open(path, kind)?),
        };
        cache.push(Open {
            path: id.into_owned(),
            kind,
            db: db.clone(),
            found: None,
        });
        drop(cache);
        self.dsp_cache.trim();
        Ok(DspLease {
            db,
            _trim: Trim(&self.dsp_cache),
        })
    }
    /// Closes this store's connections to the DSP's databases, as once it's deleted: one still
    /// leased closes as its lease ends.
    pub fn forget_dsp(&self, dsp: &str) {
        let folder = self.config.root.join("dsps").join(dsp);
        self.dsp_cache
            .0
            .borrow_mut()
            .retain(|open| !Path::new(&open.path).starts_with(&folder));
    }
    pub fn initialize_dsp(&self, id: &str) -> Result<Db> {
        private_dir(&self.dsp_folder(id)?)?;
        for area in ["data", "config", "state", "secrets"] {
            self.area(id, area)?;
        }
        Db::create_dsp(
            &self.area(id, "data")?.join("dispatch.sqlite"),
            id,
            self.feature_owner(id)?.as_deref(),
        )
    }
}

#[cfg(test)]
#[path = "../tests/backend/store.rs"]
mod tests;
