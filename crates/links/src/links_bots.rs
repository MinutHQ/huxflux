use huxflux_access::{NewBot, add_bot};
use huxflux_files::{Files, Who, save_file};
use huxflux_kernel::{LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    links_model::{BotChoice, Pictures},
    links_protocol::Found,
    links_store,
};

/// Gives each its key, which waits encrypted until the other system has it.
pub(crate) fn let_in(
    tx: &mut Tx<'_>,
    caller: Caller,
    files: &Files,
    link: LinkId,
    chosen: Vec<(Found, BotChoice)>,
    pictures: &Pictures,
) -> Result<()> {
    for (bot, BotChoice { code, rights, writers }) in chosen {
        // Kept for good, because old messages still show it.
        let used_by = format!("bot:{link}:{code}");
        let picture = pictures.get(&code);
        let picture =
            picture.map(|picture| save_file(tx, files, picture, Who::User, &used_by)).transpose()?;
        let new = NewBot {
            code,
            name: bot.name,
            description: bot.description,
            picture: picture.map(|file| file.hash),
            writers,
        };
        let (id, key) = add_bot(tx, caller, link, new, rights)?;
        links_store::add_bot(tx.connection(), id, link, &bot.address, &key)?;
    }
    Ok(())
}
