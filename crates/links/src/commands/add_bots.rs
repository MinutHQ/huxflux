use huxflux_files::Files;
use huxflux_kernel::{LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    links_bots::let_in,
    links_events::LinksEvent,
    links_model::{BotChoice, Pictures, chosen},
    links_protocol::Found,
    links_queries::system_of,
};

/// Lets more bots of a linked system in. `listed` is what that system offers now.
pub fn add_bots(
    tx: &mut Tx<'_>,
    caller: Caller,
    files: &Files,
    link: LinkId,
    (listed, pictures): (&[Found], &Pictures),
    choices: Vec<BotChoice>,
) -> Result<()> {
    caller.require_user()?;
    system_of(tx.connection(), link)?;
    let_in(tx, caller, files, link, chosen(listed, choices)?, pictures)?;
    let changed = LinksEvent::Changed { id: link };
    tx.publish(NewEvent::new(format!("link:{link}"), Some(caller.name()), &changed)?)
}
