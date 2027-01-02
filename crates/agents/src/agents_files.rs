//! Files that come and go with messages, and files from an agent's machine.

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_files::{Files, StoredFile, Who, save_file, use_file};
use huxflux_kernel::{CommandId, Error, ErrorKind, FileHash, MachineId, Result};
use huxflux_protocol::{Attachment, COMMAND_DONE, Failure, RunnerEvent};
use huxflux_store::{NewEvent, Tx};
use serde_json::{Value, json};

use crate::{
    agents_events::AgentEvent,
    agents_files_store,
    agents_model::{AgentFile, MAX_FILES, NewAttachment, check_file_name},
};

/// Keeps the files for a message, and lets everyone who gets it read them.
pub(crate) fn attach(
    tx: &mut Tx<'_>,
    files: Vec<NewAttachment>,
    owner: Who,
    readers: &[Who],
    used_by: &str,
) -> Result<Vec<Attachment>> {
    if files.len() > MAX_FILES {
        return Err(Error::invalid("too_many_files", format!("Send at most {MAX_FILES} files at once.")));
    }
    let attach = |NewAttachment { hash, name }| {
        let name = check_file_name(&name)?.to_owned();
        let file = use_file(tx, owner, hash, readers, used_by)?;
        Ok(attachment(hash, name, file))
    };
    files.into_iter().map(attach).collect()
}

/// The hub's own look at the file counts, whatever its sender said.
fn attachment(hash: FileHash, name: String, file: StoredFile) -> Attachment {
    let (width, height) = (file.pixels.map(|size| size.width), file.pixels.map(|size| size.height));
    Attachment { hash, name, size: file.size, media_type: file.media_type, width, height }
}

/// Moves images out of what an agent said into the file storage. The transcript is loaded often and stays small.
pub(crate) fn store_images(tx: &mut Tx<'_>, files: &Files, content: &mut Value, used_by: &str) -> Result<()> {
    match content {
        Value::Array(items) => items.iter_mut().try_for_each(|item| store_images(tx, files, item, used_by)),
        Value::Object(fields) => {
            let is_image = fields.get("type").is_some_and(|kind| kind == "image");
            let data = fields.get("data").filter(|_| is_image).and_then(Value::as_str);
            if let Some(image) = data.and_then(|data| STANDARD.decode(data).ok()) {
                let file = save_file(tx, files, &image, Who::User, used_by)?;
                fields.remove("data");
                let file = json!({ "hash": file.hash, "size": file.size, "media_type": file.media_type,
                    "width": file.pixels.map(|size| size.width), "height": file.pixels.map(|size| size.height) });
                fields.insert("file".into(), file);
                return Ok(());
            }
            fields.values_mut().try_for_each(|field| store_images(tx, files, field, used_by))
        }
        _ => Ok(()),
    }
}

/// The machine has uploaded a file that the user asked for, or could not. False if this is about something else.
pub(crate) fn fetched(
    tx: &mut Tx<'_>,
    machine: MachineId,
    command: CommandId,
    event: &RunnerEvent,
) -> Result<bool> {
    let Some(mut file) = agents_files_store::waiting_for(tx.connection(), machine, command)? else {
        return Ok(false);
    };
    if event.kind == COMMAND_DONE {
        let sent: Attachment = event.content()?;
        match use_file(tx, Who::Machine(machine), sent.hash, &[Who::User], &file.id.to_string()) {
            Ok(stored) => {
                file.file = Some(attachment(sent.hash, sent.name, stored));
            }
            // Otherwise the user would wait forever.
            Err(error) if error.kind() == ErrorKind::NotFound => {
                file.failure = Some(Failure { code: error.code().into(), message: error.message().into() });
            }
            Err(error) => return Err(error),
        }
    } else {
        file.failure = Some(event.content()?);
    }
    agents_files_store::save(tx.connection(), &file)?;
    publish(tx, &file, None)?;
    Ok(true)
}

pub(crate) fn publish(tx: &mut Tx<'_>, file: &AgentFile, actor: Option<String>) -> Result<()> {
    tx.publish(NewEvent::new(format!("agent:{}", file.agent), actor, &AgentEvent::FileChanged(file.clone()))?)
}
