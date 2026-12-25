//! The AI Support worker's files, which the release before this one still ships: Production keeps
//! that release to roll back to, so its build must still verify. No build made since has them, and this goes with the worker's
//! tables, one release later (`ops/rollback-storage.md`).
use crate::Result;
use serde_json::Value;

/// Every file of the worker's, and no other of its folders'.
pub(crate) const RESOURCES: &[&str] = &[
    "services/rust/dispatch-support-worker",
    "services/support-worker/dispatch-support-worker.service",
    "services/support-worker/support-collection.py",
    "services/support-worker/hermes/runner.py",
    "services/support-worker/hermes/host-sandbox.py",
    "services/support-worker/hermes/browser.mjs",
    "services/support-worker/hermes/profiles/analyst.json",
    "services/support-worker/hermes/profiles/builder.json",
    "services/support-worker/hermes/profiles/reviewer.json",
    "services/support-worker/hermes/plugin/plugin.yaml",
    "services/support-worker/hermes/plugin/__init__.py",
    "services/support-worker/hermes/skills/browser-investigation/SKILL.md",
    "services/support-worker/hermes/skills/dispatch-context/SKILL.md",
    "services/support-worker/hermes/skills/independent-verification/SKILL.md",
    "services/support-worker/hermes/skills/proposal-analysis/SKILL.md",
    "services/support-worker/hermes/skills/approved-implementation/SKILL.md",
    "services/support-worker/hermes/skills/queue-correction/SKILL.md",
    "services/support-worker/browseros-release.json",
];

/// The worker's files a build must hold, by the marker in its build-info.json: none without one.
pub(crate) fn resources(metadata: &Value) -> Result<&'static [&'static str]> {
    match metadata.get("supportWorker") {
        None => Ok(&[]),
        Some(value) if value == 2 => Ok(RESOURCES),
        _ => Err("Unsupported support worker artifact version".into()),
    }
}
