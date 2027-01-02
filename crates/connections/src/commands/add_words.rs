use huxflux_agents::{NewMessage, send_message, tags_of_bot};
use huxflux_kernel::{ConnectionId, Error, FileHash, OutsideRequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    connections_model::{Request, check_key, check_text},
    connections_queries::{find, now},
    connections_store,
};

/// More for a request that hasn't ended. It then ends when the agent is done with this too.
pub fn add_words(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    id: OutsideRequestId,
    text: &str,
    key: Option<&str>,
) -> Result<()> {
    check_text(text)?;
    let request = find(tx.connection(), me, id)?;
    let fingerprint = FileHash::of(format!("{id} {text}").as_bytes()).to_string();
    if let Some(key) = key {
        check_key(key)?;
        if let Some((known, _)) = connections_store::with_key(tx.connection(), me, key)? {
            let text = "Something else was sent with this key.";
            return if known == fingerprint { Ok(()) } else { Err(Error::conflict("key_reused", text)) };
        }
        connections_store::save_key(tx.connection(), me, key, &fingerprint, id)?;
    }
    if now(tx.connection(), request.clone())?.state.has_ended() {
        let text = "This request has ended. Send a new one to the same agent instead.";
        return Err(Error::conflict("request_ended", text));
    }
    let new = NewMessage { text: text.into(), tags: tags_of_bot(text), ..NewMessage::default() };
    let sent = send_message(tx, Caller::Outside(me), request.agent, new)?;
    if request.task.is_none() && request.project.is_none() {
        connections_store::save(tx.connection(), &Request { message: Some(sent), ..request })?;
    }
    Ok(())
}
