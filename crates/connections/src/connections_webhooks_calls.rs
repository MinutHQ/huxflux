//! Sends events to the webhooks of outside agents, as MCP Events describes it.

use std::collections::BTreeMap;

use huxflux_access::{Rights, rights};
use huxflux_kernel::{ConnectionId, ErrorKind, Result};
use huxflux_store::Tx;
use reqwest::{StatusCode, header::CONTENT_TYPE};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    connections_callbacks_model::wait_ms,
    connections_callbacks_service::Around,
    connections_mcp_events::FORBIDDEN,
    connections_outbound::{Failure, send},
    connections_tell::message_id,
    connections_webhooks_model::{Delivery, Message, Webhook, safe_cursor},
    connections_webhooks_store as store,
};

pub(crate) async fn tell_event(around: &Around, webhook: String, id: String) -> Result<()> {
    let Some((webhook, message)) =
        around.store.read(move |connection| ready(connection, &webhook, &id)).await?
    else {
        return Ok(());
    };
    let sent = post(around, &webhook, &message.id, &message.body).await;
    if let Err(failure) = sent {
        tracing::info!("sending an event to {} failed: {failure:?}", webhook.id);
    }
    around.store.write(move |tx| settle(tx, &webhook.id, &message, sent)).await
}

/// Checked again right before each call, because a right can be gone since. `None` if there is nothing to send.
fn ready(connection: &Connection, webhook: &str, id: &str) -> Result<Option<(Webhook, Message)>> {
    let (Some(webhook), Some(message)) =
        (store::find(connection, webhook)?, store::message(connection, webhook, id)?)
    else {
        return Ok(None);
    };
    if !allowed(connection, webhook.interest.connection)?.is_some_and(|rights| rights.may_call(&webhook.url))
    {
        return Ok(None);
    }
    let (_, first) = store::waiting(connection, &webhook.id)?;
    let mut body: Value = serde_json::from_str(&message.body)?;
    if let Some(body) = body.as_object_mut() {
        body.insert("cursor".into(), json!(safe_cursor(message.seq, first).to_string()));
    }
    let message = Message { body: body.to_string(), ..message };
    Ok(Some((webhook, message)))
}

/// `None` if the user has taken back the key.
fn allowed(connection: &Connection, owner: ConnectionId) -> Result<Option<Rights>> {
    match rights(connection, owner) {
        Err(error) if error.kind() == ErrorKind::Denied => Ok(None),
        rights => rights.map(Some),
    }
}

async fn post(around: &Around, webhook: &Webhook, id: &str, body: &str) -> Result<(), Failure> {
    // Again for each try, because receivers refuse what was signed long ago.
    let now_ms = around.store.clock.now().as_millisecond();
    let request = around.outbound.post(&webhook.url).map(|request| {
        request
            .header(CONTENT_TYPE, "application/json")
            .header("webhook-id", id)
            .header("webhook-timestamp", now_ms / 1000)
            .header("webhook-signature", webhook.secrets.signatures(id, now_ms, body))
            .header("X-MCP-Subscription-Id", &webhook.id)
            .body(body.to_owned())
    });
    send(request).await
}

fn settle(tx: &Tx<'_>, webhook: &str, message: &Message, sent: Result<(), Failure>) -> Result<()> {
    let connection = tx.connection();
    let Some(Webhook { delivery, .. }) = store::find(connection, webhook)? else { return Ok(()) };
    let now_ms = tx.now().as_millisecond();
    let failure = match sent {
        Ok(()) => {
            store::remove_message(connection, webhook, &message.id)?;
            let delivery = Delivery { last_at_ms: Some(now_ms), ..Delivery::NEW };
            return store::save_delivery(connection, webhook, &delivery);
        }
        // The receiver doesn't want this one. That says nothing about the others.
        Err(Failure::Refused(StatusCode::GONE | StatusCode::PAYLOAD_TOO_LARGE)) => {
            return store::remove_message(connection, webhook, &message.id);
        }
        Err(failure) => failure,
    };
    let mut delivery = Delivery {
        last_error: Some(failure.category().into()),
        failed_since_ms: delivery.failed_since_ms.or(Some(now_ms)),
        ..delivery
    };
    let failures = message.failures + 1;
    if let Some(wait) = wait_ms(failures) {
        store::try_again(connection, webhook, &message.id, failures, now_ms + wait)?;
    } else if delivery.last_at_ms.is_some_and(|last_ms| last_ms >= message.added_at_ms) {
        // It accepts others, so waiting longer for this one helps nobody.
        store::remove_message(connection, webhook, &message.id)?;
    } else {
        delivery.is_active = false;
    }
    store::save_delivery(connection, webhook, &delivery)
}

/// Deletes the webhooks that have ended. Returns those that should hear why.
pub(crate) async fn sweep(around: &Around) -> Result<Vec<Webhook>> {
    let now_ms = around.store.clock.now().as_millisecond();
    let ended = around.store.read(move |connection| ended(connection, now_ms)).await?;
    if ended.is_empty() {
        return Ok(Vec::new());
    }
    let remove = around.store.write(move |tx| {
        let mut left = Vec::new();
        for (webhook, hears_why) in ended {
            if store::remove(tx.connection(), &webhook.id)? && hears_why {
                left.push(webhook);
            }
        }
        Ok(left)
    });
    remove.await
}

fn ended(connection: &Connection, now_ms: i64) -> Result<Vec<(Webhook, bool)>> {
    let mut known = BTreeMap::new();
    let mut ended = Vec::new();
    for webhook in store::all(connection)? {
        let owner = webhook.interest.connection;
        if let std::collections::btree_map::Entry::Vacant(place) = known.entry(owner) {
            place.insert(allowed(connection, owner)?);
        }
        match known.get(&owner).and_then(Option::as_ref) {
            None => ended.push((webhook, true)),
            // An address that the user withdrew isn't called again, not even to say that.
            Some(rights) if !rights.may_call(&webhook.url) || webhook.expires_at_ms <= now_ms => {
                ended.push((webhook, false));
            }
            Some(_) => {}
        }
    }
    Ok(ended)
}

/// The last thing that a receiver hears once the key was taken back. Tried once, and never with news.
pub(crate) async fn say_goodbye(around: &Around, webhook: &Webhook) -> Result<()> {
    let text = "The user has taken back the key.";
    let error = json!({ "code": FORBIDDEN, "message": text, "data": { "reason": "key_removed" } });
    let body = json!({ "type": "terminated", "error": error }).to_string();
    if let Err(failure) = post(around, webhook, &message_id("msg_terminated")?, &body).await {
        tracing::info!("saying that {} has ended failed: {failure:?}", webhook.id);
    }
    Ok(())
}
