use crate::{
    MAX_BYTES, REPOSITORY, Result, artifact,
    io::{self, System},
    require,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Provenance {
    pub(crate) repository: String,
    pub(crate) commit: String,
    pub(crate) version: String,
    pub(crate) workflow_run: u64,
    pub(crate) workflow_attempt: u64,
    pub(crate) artifact_id: u64,
    pub(crate) artifact_digest: String,
    pub(crate) build_sha256: String,
    pub(crate) attestation_sha256: String,
    pub(crate) runtime_digest: String,
    pub(crate) archive_sha256: String,
}

pub use dispatch_shared::runs::{latest_run, passed};
/// The build `name` that `run`, a push run of the checks, published, none before it did. Its
/// `publish` job publishes it once every suite but the browser one passed, so while that suite
/// still runs; a failed run's build stays where it is.
pub fn published_build(system: &dyn System, run: &Value, name: &str) -> Result<Option<Value>> {
    let passed = passed(run);
    // A run going again still holds the build of the attempt before it, the one that may
    // have failed: only once it passed is that build its own.
    let first = run["status"] != "completed" && run["run_attempt"].as_u64().unwrap_or(1) == 1;
    if !passed && !first {
        return Ok(None);
    }
    let record = build(system, run, name)?;
    // In a run still going the build's name says nothing of who uploaded it. Its publish
    // job's success does: the job fails when another took the name first.
    if record.is_some() && !passed && !job_passed(system, run, "publish")? {
        return Ok(None);
    }
    Ok(record)
}
/// Whether the job `name` of `run` ended in success.
fn job_passed(system: &dyn System, run: &Value, name: &str) -> Result<bool> {
    let id = run["id"].as_u64().ok_or("Invalid workflow id")?;
    let jobs = io::github(system, &format!("actions/runs/{id}/jobs?per_page=100"))?;
    Ok(jobs["jobs"]
        .as_array()
        .ok_or("Missing jobs")?
        .iter()
        .any(|job| job["name"] == name && job["conclusion"] == "success"))
}
/// The unexpired build `name` that `run` holds.
pub fn build(system: &dyn System, run: &Value, name: &str) -> Result<Option<Value>> {
    let id = run["id"].as_u64().ok_or("Invalid workflow id")?;
    let artifacts = io::github(system, &format!("actions/runs/{id}/artifacts?per_page=100"))?;
    let matches: Vec<_> = artifacts["artifacts"]
        .as_array()
        .ok_or("Missing artifacts")?
        .iter()
        .filter(|a| a["name"] == name && a["expired"] == false)
        .collect();
    require(matches.len() <= 1, "The run's build is ambiguous")?;
    Ok(matches.first().map(|record| (*record).clone()))
}
/// Downloads the build `record` names into `directory`, its package as `build.tar.gz` there,
/// and unpacks it as `candidate` once GitHub attests to the package: the build of `commit`,
/// whole by its own inventory.
pub fn download_run(
    system: &dyn System,
    record: &Value,
    directory: &Path,
    commit: &str,
) -> Result<artifact::Manifest> {
    let size = record["size_in_bytes"].as_u64().unwrap_or(0);
    require(size > 0 && size <= MAX_BYTES, "Invalid artifact size")?;
    let id = record["id"].as_u64().ok_or("Invalid artifact id")?;
    let download = directory.join("artifact.zip");
    system.command(
        &[
            "gh",
            "api",
            &format!("repos/{REPOSITORY}/actions/artifacts/{id}/zip"),
        ],
        None,
        180,
        Some(&download),
    )?;
    let package = directory.join("build.tar.gz");
    artifact::extract_actions(
        &download,
        size,
        record["digest"].as_str().unwrap_or(""),
        &package,
    )?;
    // Nothing of the package is opened before GitHub attests to it.
    verify_attestation(system, &package, commit)?;
    artifact::unpack(&package, &directory.join("candidate"))?;
    artifact::verify(&directory.join("candidate"), Some(commit))
}
/// Requires GitHub's attestation that the checks' build job, on a runner of GitHub's, built
/// `package` from `commit`. Any job of a run can upload under a build's name; only its build job
/// can attest to what it built.
fn verify_attestation(system: &dyn System, package: &Path, commit: &str) -> Result<()> {
    system.command(
        &[
            "gh",
            "attestation",
            "verify",
            package.to_str().ok_or("Invalid package path")?,
            "--repo",
            REPOSITORY,
            "--signer-workflow",
            &format!("{REPOSITORY}/.github/workflows/checks.yml"),
            "--source-digest",
            commit,
            "--deny-self-hosted-runners",
        ],
        None,
        120,
        None,
    )?;
    Ok(())
}
pub fn version(value: &str) -> Result<Vec<u64>> {
    require(
        regex::Regex::new(r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")?
            .is_match(value),
        "Stable semantic version required",
    )?;
    Ok(value
        .split('.')
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?)
}
pub fn release_version(release: &Value) -> Result<String> {
    require(
        release["draft"] == false
            && release["prerelease"] == false
            && release["published_at"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
        "Published stable release required",
    )?;
    let tag = release["tag_name"].as_str().unwrap_or("");
    let value = tag.strip_prefix('v').ok_or("Version tag required")?;
    version(value)?;
    Ok(value.into())
}
pub fn public_github(system: &dyn System, endpoint: &str) -> Result<Value> {
    io::json_response(system.request(
        &format!("https://api.github.com/repos/{REPOSITORY}/{endpoint}"),
        false,
        true,
        30,
    )?)
}
pub fn latest_tag(system: &dyn System) -> Option<String> {
    let mut url = format!("https://github.com/{REPOSITORY}/releases/latest");
    // A moved repository first redirects to the same page under its new name.
    for _ in 0..2 {
        let response = system.request(&url, true, false, 15).ok()?;
        let location = response.location?;
        let path = crate::web_path(&location)?;
        match response.status {
            302 => return path.strip_prefix("releases/tag/").map(str::to_owned),
            301 | 307 | 308 if path == "releases/latest" => url = location,
            _ => return None,
        }
    }
    None
}
pub fn release_commit(system: &dyn System, tag: &str) -> Result<String> {
    require(tag.starts_with('v'), "Version tag required")?;
    version(&tag[1..])?;
    let mut object = public_github(system, &format!("git/ref/tags/{tag}"))?["object"].clone();
    for _ in 0..5 {
        if object["type"] == "commit" {
            break;
        }
        let sha = object["sha"].as_str().unwrap_or("");
        require(
            object["type"] == "tag" && artifact::hex(sha, 40),
            "Invalid tag",
        )?;
        object = public_github(system, &format!("git/tags/{sha}"))?["object"].clone();
    }
    let commit = io::text(&object, "sha");
    require(
        object["type"] == "commit" && artifact::hex(&commit, 40),
        "Invalid tag commit",
    )?;
    let comparison = public_github(system, &format!("compare/{commit}...main"))?;
    require(
        matches!(comparison["status"].as_str(), Some("ahead" | "identical")),
        "Release is not part of main",
    )?;
    Ok(commit)
}
pub fn download_asset(
    system: &dyn System,
    release: &Value,
    name: &str,
    target: &Path,
) -> Result<()> {
    let assets: Vec<_> = release["assets"]
        .as_array()
        .ok_or("Missing release assets")?
        .iter()
        .filter(|a| a["name"] == name && a["state"] == "uploaded")
        .collect();
    require(assets.len() == 1, "Release asset missing or duplicated")?;
    let asset = assets[0];
    let size = asset["size"].as_u64().unwrap_or(0);
    require(size > 0 && size <= MAX_BYTES, "Invalid release asset size")?;
    // The URL GitHub reports, under any of this repository's names, for exactly this asset.
    let url = io::text(asset, "browser_download_url");
    require(
        crate::web_path(&url)
            == Some(&format!(
                "releases/download/{}/{name}",
                io::text(release, "tag_name")
            )),
        "Unexpected release asset URL",
    )?;
    let expected = io::text(asset, "digest");
    require(
        expected
            .strip_prefix("sha256:")
            .is_some_and(|h| artifact::hex(h, 64)),
        "GitHub asset digest required",
    )?;
    let mut response = system.request(&url, false, true, 60)?;
    require(response.status == 200, "Release download failed")?;
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(target)?;
    let (mut digest, mut total) = (Sha256::new(), 0u64);
    let mut bytes = [0; 65536];
    loop {
        let n = response.body.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        require(total <= size, "Download exceeds declared size")?;
        digest.update(&bytes[..n]);
        output.write_all(&bytes[..n])?;
    }
    require(
        total == size && format!("sha256:{}", crate::to_hex(&digest.finalize())) == expected,
        "GitHub asset digest mismatch",
    )
}
