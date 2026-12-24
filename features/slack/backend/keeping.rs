//! What Import Files and Sync Canvases share in trying to keep one thing from Slack where the
//! DSP keeps its files (the `files` contract): how a try begins, and what it came to. When it's
//! tried again is `work`'s.
use super::{bot::Bot, work};
use dispatch_core::{Code, Error, Result, State};
use dispatch_documents_contract::{self as files, Files};
use serde_json::{Value, json};
use std::sync::Arc;

/// What Slack answers of a file no longer there.
const GONE: Code = Code::new("slack_file_gone");

/// What a try came to: `Done` is what's kept of one that succeeded, and `Status` how the
/// integration lists one it left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<Done, Status> {
    Done(Done),
    /// Left as it is, for `reason`.
    Left {
        status: Status,
        reason: String,
    },
    /// Tried again at `at`, in milliseconds, for `reason`; `counted` when it's a failure, which
    /// counts towards giving up.
    Later {
        reason: String,
        at: i64,
        counted: bool,
    },
}
impl<Done, Status> Outcome<Done, Status> {
    /// Waits a while, uncounted, for `reason`.
    pub fn wait(reason: &str) -> Self {
        Self::Later {
            reason: reason.to_owned(),
            at: work::waited(),
            counted: false,
        }
    }
    pub fn left(status: Status, reason: &str) -> Self {
        Self::Left {
            status,
            reason: reason.to_owned(),
        }
    }
    /// What `error` makes of a try after `attempts` counted failures: it waits uncounted for an
    /// approval or the workspace to work again, or for the DSP disabled meanwhile to be enabled,
    /// is tried again later each time, or is given up, left as `failed`.
    pub fn failure(error: &Error, attempts: i64, failed: Status) -> Self {
        match work::again(error, attempts) {
            Some((at, counted)) => Self::Later {
                reason: error.code.clone(),
                at,
                counted,
            },
            None => Self::left(failed, &error.code),
        }
    }
}

/// What keeps the DSP's files, once it's ready to; or else why a try waits.
pub async fn ready_files(
    state: &Arc<State>,
    dsp: &str,
) -> Result<std::result::Result<&'static dyn Files, String>> {
    let at = dsp.to_owned();
    let Some(files) = state.read(move |db| files::for_dsp(db, &at)).await? else {
        return Ok(Err("slack_files_unavailable".to_owned()));
    };
    Ok(match files.unready(state, dsp).await? {
        Some(why) => Err(why),
        None => Ok(files),
    })
}

/// What Slack says of the file `file` now (`files.info`): none once it's gone from Slack.
pub async fn file_info(bot: &Bot, file: &str) -> Result<Option<Value>> {
    match bot.call("files.info", &json!({"file": file})).await {
        Err(error) if error.is(GONE) => Ok(None),
        answer => answer.map(Some),
    }
}
