use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    importer_chats_model::LeftOutChats, importer_chats_service::TOPIC, importer_chats_store as store,
    importer_events::ImportEvent,
};

/// Takes chats back that wait or failed. What is here already stays, and so does everything on the machine.
pub fn leave_out_chats(tx: &mut Tx<'_>, caller: Caller, which: &LeftOutChats) -> Result<()> {
    caller.require_user()?;
    if which.import.is_none() && which.session.is_none() || which.session.is_some() != which.harness.is_some()
    {
        let text = "Say which import, or the session of a chat with its harness.";
        return Err(Error::invalid("invalid_chats", text));
    }
    for chat in store::remove(tx.connection(), which)? {
        let left_out =
            ImportEvent::ChatLeftOut { import: chat.import, harness: chat.harness, session: chat.session };
        tx.publish(NewEvent::new(TOPIC, Some(caller.name()), &left_out)?)?;
    }
    Ok(())
}
