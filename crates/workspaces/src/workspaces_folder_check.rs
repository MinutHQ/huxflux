use std::time::Duration;

use huxflux_kernel::{MachineId, Result};
use huxflux_machines::Live;
use huxflux_protocol::{CHECK_FOLDER, CheckFolder};
use serde_json::Value;

use crate::workspaces_model::check_folder;

const PATIENCE: Duration = Duration::from_secs(10);

/// Fails if work can't start in this folder. Returns why it couldn't be checked, if the machine can't say it now.
pub async fn check_folder_there(live: &Live, machine: MachineId, folder: &str) -> Result<Option<String>> {
    let content = CheckFolder { folder: check_folder(folder)?.into() };
    let Err(error) = live.ask::<Value>(machine, CHECK_FOLDER, &content, PATIENCE).await else {
        return Ok(None);
    };
    if ["folder_missing", "folder_closed"].contains(&error.code()) {
        return Err(error);
    }
    let text = match error.code() {
        "unknown_question" => "The version of Huxflux on that machine is too old to check the folder.",
        "machine_not_connected" => {
            "That machine isn't connected, so nobody knows yet whether the folder exists."
        }
        _ => "The machine didn't say whether the folder exists.",
    };
    Ok(Some(text.into()))
}
