//! What stands between a backup checked on Dev and publication: Production still holding that very
//! backup, taken within six hours, and still starting under the config it was checked with.
use super::*;
use crate::releases::Provenance;
use std::collections::BTreeMap;

/// Hashes on Production each file of the backup at `destination`, and its startup config now. It
/// goes behind everything else there, as it reads the whole backup.
fn inventory_script(destination: &str) -> String {
    format!(
        r#"set -eu
nice -n 19 python3 -c 'import hashlib,json,os,stat,sys
def digest(path):
    found=hashlib.sha256()
    with open(path,"rb") as file:
        for part in iter(lambda: file.read(1<<20),b""):
            found.update(part)
    return found.hexdigest()
def refuse(error):
    raise error
root,config=sys.argv[1:]
files={{}}
for folder,folders,names in os.walk(root,onerror=refuse):
    for name in folders+names:
        path=os.path.join(folder,name)
        mode=os.lstat(path).st_mode
        if stat.S_ISDIR(mode):
            continue
        if not stat.S_ISREG(mode):
            sys.exit("The backup holds more than files and folders")
        files[os.path.relpath(path,root)]=digest(path)
print(json.dumps({{"inventory":files,"startupConfigSha256":digest(config)}}))' {destination} "$HOME/dispatch-platform/public/config/platform.env""#
    )
}

impl Release<'_> {
    /// Requires Production to hold the backup Dev checked, file by file, and to start under the
    /// same config. Production hashes them itself: the backup is copied to Dev once.
    pub(super) fn backup_unchanged(&self, prepared: &Provenance) -> Result<()> {
        let backup = self.checked_backup(prepared)?;
        say("Checking that Production's backup is still the one Dev checked");
        let output = self
            .on_production(&inventory_script(&backup.destination), 900)
            .map_err(|_| "Production couldn't hash its backup; private output suppressed")?;
        let mut found = backup::reported(&output, "inventory")?;
        let inventory: BTreeMap<String, String> =
            serde_json::from_value(found["inventory"].take())?;
        require(
            local::content(&inventory)? == backup.proof.content_sha256
                && found["startupConfigSha256"] == backup.proof.config_sha256,
            "Backup data or startup config changed after Dev verification",
        )
    }
    /// Only local reads after readiness: preserve the original capture deadline even when
    /// readiness waited, and bind the live startup config and runtime observed by that final check.
    pub(super) fn ready_rehearsal(&self, prepared: &Provenance) -> Result<()> {
        let backup = self.checked_backup(prepared)?;
        let ready = io::read_json(&self.output.join(production::CHECKED))?;
        require(
            ready["startupConfigSha256"] == backup.proof.config_sha256,
            "Production startup config changed after Dev rehearsal",
        )?;
        backup.rolls_back_to(&ready["release"])
    }
    /// How the release, and the one Production ran, started on a copy of its backup, when the
    /// release brought migrations.
    pub(super) fn rehearsal(&self) -> Result<Option<Value>> {
        if !self.backup_path().try_exists()? {
            return Ok(None);
        }
        let proof = &io::read_json(&self.backup_path())?["proof"];
        Ok(Some(
            json!({"upgrade":proof["upgrade"],"rollback":proof["rollback"]}),
        ))
    }
}
