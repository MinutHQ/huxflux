//! Tells outside agents what happened: on the hub's log, which they read, and to their webhooks.

use huxflux_kernel::{ConnectionId, OutsideRequestId, Result, random};
use huxflux_protocol::Event;
use huxflux_store::{NewEvent, Tx, next_seq};
use serde_json::{Value, json};

use crate::{
    connections_events::{described, known, topic_of},
    connections_told::ConnectionEvent,
    connections_webhooks_model::Message,
    connections_webhooks_store as webhooks,
};

/// For one webhook. A receiver that is away for longer reads the newest state instead.
pub(crate) const MOST_WAITING: usize = 1000;

/// Both in one transaction with what happened, so that none of it can be lost or invented.
pub(crate) fn tell(tx: &mut Tx<'_>, owner: ConnectionId, kind: &'static str, data: Value) -> Result<()> {
    let (seq, at_ms) = (next_seq(tx.connection())?, tx.now().as_millisecond());
    if known(kind).is_some() {
        let request = data.get("request").and_then(|id| id.as_str()?.parse::<OutsideRequestId>().ok());
        let event =
            Event { seq, at_ms, topic: topic_of(owner), kind: kind.into(), actor: None, data: data.clone() };
        for webhook in webhooks::interested(tx.connection(), owner, kind, request, at_ms)? {
            queue(tx, &webhook, &event)?;
        }
    }
    tx.publish(NewEvent::new(topic_of(owner), None, &ConnectionEvent::Told { name: kind.into(), data })?)
}

pub(crate) fn queue(tx: &Tx<'_>, webhook: &str, event: &Event) -> Result<()> {
    let (waiting, _) = webhooks::waiting(tx.connection(), webhook)?;
    if waiting < MOST_WAITING {
        return add(tx, webhook, "msg", event.seq, &described(event));
    }
    webhooks::drop_messages(tx.connection(), webhook)?;
    add(tx, webhook, "msg_gap", event.seq, &json!({ "type": "gap" }))
}

fn add(tx: &Tx<'_>, webhook: &str, kind: &str, seq: u64, body: &Value) -> Result<()> {
    let (id, added_at_ms) = (message_id(kind)?, tx.now().as_millisecond());
    let message = Message { id, seq, body: body.to_string(), added_at_ms, failures: 0 };
    webhooks::add_message(tx.connection(), webhook, &message)
}

/// Says nothing about the event, and nobody can guess it.
pub(crate) fn message_id(kind: &str) -> Result<String> {
    let bytes = random::<16>()?;
    Ok(format!("{kind}_{:032x}", u128::from_be_bytes(bytes)))
}
