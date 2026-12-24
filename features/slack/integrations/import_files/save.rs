//! Saving one file Slack told of: where it goes, what Slack says of it, who posted it, and its
//! bytes, streamed from Slack to where the DSP keeps its files as they arrive, never held whole.
//! Only a file Slack hosts is saved, up to the largest where it goes takes. What can't be done
//! yet waits: while nothing keeps the DSP's files, or what keeps them isn't ready, or the
//! workspace's admin hasn't approved reading files. A failure is tried again, later each time.
use super::{
    LINKING,
    storage::{Described, Import, ImportStore, Outcome, Status},
};
use crate::backend::{author, bot::Bot, channel_links::storage::LinkStore, keeping, slack::text};
use dispatch_core::{Changes, Result, State, server::http::upload::Upload};
use dispatch_documents_contract::Incoming;
use std::sync::Arc;

/// Where a file came from, as where it's saved says.
const FROM: &str = "Slack";

/// Tries to save `import` for the DSP `dsp`: what it came to.
pub(super) async fn one(state: &Arc<State>, dsp: &str, import: &Import) -> Outcome {
    match attempt(state, dsp, import).await {
        Ok(outcome) => outcome,
        Err(error) => Outcome::failure(&error, import.attempts, Status::Failed),
    }
}

async fn attempt(state: &Arc<State>, dsp: &str, import: &Import) -> Result<Outcome> {
    let files = match keeping::ready_files(state, dsp).await? {
        Ok(files) => files,
        Err(why) => return Ok(Outcome::wait(&why)),
    };
    let (at, team, channel) = (dsp.to_owned(), import.team.clone(), import.channel.clone());
    let link = state
        .read(move |db| db.slack_channel_link(&at, &LINKING, &team, &channel))
        .await?;
    let Some(link) = link else {
        return Ok(Outcome::left(Status::Skipped, "slack_import_unlinked"));
    };
    let bot = Bot::new(state, dsp, &import.team);
    let Some(info) = keeping::file_info(&bot, &import.file).await? else {
        return Ok(Outcome::left(Status::Gone, "slack_file_gone"));
    };
    let file = &info["file"];
    if file["mode"] != "hosted" {
        return Ok(Outcome::left(Status::Skipped, "slack_file_not_hosted"));
    }
    let (by, shown) = author::of(&bot, file["user"].as_str()).await?;
    let described = Described {
        name: text(&file["name"]).unwrap_or_else(|| import.file.clone()),
        mime: text(&file["mimetype"]).unwrap_or_else(|| "application/octet-stream".into()),
        size: file["size"].as_i64().unwrap_or(0),
        posted_by: text(&file["user"]),
        posted_name: Some(shown),
    };
    let (at, team, id, kept) = (
        dsp.to_owned(),
        import.team.clone(),
        import.file.clone(),
        described.clone(),
    );
    state
        .write(Changes::Everything, move |db| {
            db.describe_slack_import(&at, &team, &id, &kept)
        })
        .await?;
    let size = u64::try_from(described.size).unwrap_or(0);
    if size > files.largest() {
        return Ok(Outcome::left(Status::TooLarge, "upload_too_large"));
    }
    let Some(url) = file["url_private_download"].as_str() else {
        return Ok(Outcome::left(Status::Skipped, "slack_file_not_hosted"));
    };
    let bytes = bot.download(url, &described.mime).await?;
    let incoming = Incoming {
        name: described.name,
        mime: described.mime,
        bytes: Upload::streamed(size, files.largest(), bytes).await?,
        by,
        from: FROM,
    };
    match files.save(state, dsp, &link.folder, incoming).await {
        Ok(saved) => Ok(Outcome::Done(saved)),
        Err(error) if error.code == "files_folder_not_found" => {
            Ok(Outcome::left(Status::Failed, "slack_import_folder_gone"))
        }
        Err(error) => Err(error),
    }
}
