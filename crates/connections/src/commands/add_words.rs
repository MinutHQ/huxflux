use huxflux_agents::send_message;
use huxflux_kernel::{ConnectionId, Error, FileHash, OutsideRequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    connections_model::{Request, check_key, check_text},
    connections_queries::{find, now},
    connections_store,
    connections_voice::Voice,
};

/// More for a request that hasn't ended. It then ends when the agent is done with this too.
pub fn add_words(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    id: OutsideRequestId,
    (text, voice): (&str, &Voice),
    key: Option<&str>,
) -> Result<()> {
    check_text(text)?;
    let request = find(tx.connection(), me, id)?;
    let guest = voice.guest(tx.connection(), me)?;
    let fingerprint = FileHash::of(&serde_json::to_vec(&(id, text, voice))?).to_string();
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
    let sent = send_message(tx, Caller::Outside(me), request.agent, voice.message(text, guest))?;
    if request.message.is_some() && voice.is_for_worker() {
        connections_store::save(tx.connection(), &Request { message: Some(sent), ..request })?;
    }
    Ok(())
}
