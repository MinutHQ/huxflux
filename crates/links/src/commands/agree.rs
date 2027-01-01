use huxflux_access::add_link;
use huxflux_files::Files;
use huxflux_kernel::{Error, LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    links_bots::let_in,
    links_model::{BotChoice, Pictures, Ready, chosen},
    links_store,
};

/// The user has seen both directions and agrees. Before this, nothing is saved.
pub fn agree(
    tx: &mut Tx<'_>,
    caller: Caller,
    files: &Files,
    ready: &Ready,
    choices: Vec<BotChoice>,
    pictures: &Pictures,
) -> Result<LinkId> {
    caller.require_user()?;
    let chosen = chosen(&ready.bots, choices)?;
    if links_store::is_linked_to(tx.connection(), &ready.url)? {
        let text = "This system is linked already. Add bots to that link, or end it first.";
        return Err(Error::conflict("already_linked", text));
    }
    let link = add_link(tx, caller, &ready.system, ready.person.clone())?;
    let now_ms = tx.now().as_millisecond();
    links_store::add_system(tx.connection(), link, (&ready.url, &ready.api), &ready.credentials, now_ms)?;
    let_in(tx, caller, files, link, chosen, pictures)?;
    Ok(link)
}
