use std::collections::VecDeque;

use huxflux_access::rights;
use huxflux_kernel::{ConnectionId, Error, ErrorKind, Result};
use huxflux_protocol::Event;
use huxflux_store::{Tx, current_seq};
use rusqlite::Connection;
use serde_json::json;

use crate::{
    connections_events::{Interest, batch, check},
    connections_follow::MOST_SUBSCRIPTIONS,
    connections_outbound::may_reach,
    connections_tell::{MOST_WAITING, queue, tell},
    connections_webhooks_model::{Delivery, NewWebhook, Secrets, Webhook, address, webhook_id},
    connections_webhooks_store as store,
};

/// A page of what a new webhook has missed.
const PAGE: usize = 500;
/// Only wakes the service.
const WEBHOOK_CHANGED: &str = "webhook.changed";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscribed {
    pub id: String,
    pub expires_at_ms: i64,
    /// Everything up to here has arrived or won't come anymore.
    pub cursor: u64,
    /// Some that the client hasn't seen won't come.
    pub truncated: bool,
    /// How the calls went until now, if there was this subscription already.
    pub delivery: Option<Delivery>,
}

/// Sends events to an address that the user approved, until the client stops renewing this. Asking for the same again
/// renews it.
pub fn subscribe(tx: &mut Tx<'_>, me: ConnectionId, new: &NewWebhook) -> Result<Subscribed> {
    let interest = Interest { connection: me, name: new.name.clone(), request: new.request };
    check(tx.connection(), &interest)?;
    let url = address(&new.url)?;
    if !rights(tx.connection(), me)?.may_call(&url) {
        let text = "The user of this hub has not approved this address.";
        return Err(Error::denied("address_not_allowed", text));
    }
    if !may_reach(&url) {
        return Err(Error::denied("address_not_allowed", "This address is in a private network."));
    }
    let now_ms = tx.now().as_millisecond();
    let expires_at_ms = now_ms.saturating_add(new.lifetime.granted_ms());
    let id = webhook_id(&interest, &url);
    let subscribed = match store::find(tx.connection(), &id)? {
        Some(known) if known.expires_at_ms > now_ms => renew(tx, new, known, expires_at_ms)?,
        _ => {
            store::remove(tx.connection(), &id)?;
            if store::count(tx.connection(), me)? >= MOST_SUBSCRIPTIONS {
                let text = format!("You have {MOST_SUBSCRIPTIONS} subscriptions already.");
                return Err(Error::new(ErrorKind::Limited, "too_many_subscriptions", text));
            }
            let secrets = Secrets::new(new.secret.clone());
            let one = Webhook { id, interest, url, secrets, expires_at_ms, delivery: Delivery::NEW };
            start(tx, new, &one)?
        }
    };
    if store::waiting(tx.connection(), &subscribed.id)?.0 > 0 {
        tell(tx, me, WEBHOOK_CHANGED, json!({}))?;
    }
    Ok(subscribed)
}

/// The cursor of the client changes nothing, because the hub knows better what has arrived.
fn renew(tx: &Tx<'_>, new: &NewWebhook, known: Webhook, expires_at_ms: i64) -> Result<Subscribed> {
    let now_ms = tx.now().as_millisecond();
    let secrets = known.secrets.clone().replaced_by(new.secret.clone(), now_ms);
    let one = Webhook { secrets, expires_at_ms, ..known };
    store::save(tx.connection(), &one)?;
    if !one.delivery.is_active {
        store::save_delivery(
            tx.connection(),
            &one.id,
            &Delivery { is_active: true, ..one.delivery.clone() },
        )?;
        store::hurry(tx.connection(), &one.id, now_ms)?;
    }
    let (_, first) = store::waiting(tx.connection(), &one.id)?;
    let cursor = first.map_or(current_seq(tx.connection())?, |first| first.saturating_sub(1));
    Ok(Subscribed { id: one.id, expires_at_ms, cursor, truncated: false, delivery: Some(one.delivery) })
}

fn start(tx: &Tx<'_>, new: &NewWebhook, one: &Webhook) -> Result<Subscribed> {
    store::save(tx.connection(), one)?;
    let since_ms = new.max_age_ms.map(|age| tx.now().as_millisecond().saturating_sub_unsigned(age));
    let missed = missed(tx.connection(), &one.interest, new.cursor, since_ms)?;
    for event in &missed.events {
        queue(tx, &one.id, event)?;
    }
    let Webhook { id, expires_at_ms, .. } = one.clone();
    Ok(Subscribed { id, expires_at_ms, cursor: missed.start, truncated: missed.truncated, delivery: None })
}

struct Missed {
    events: VecDeque<Event>,
    /// Just before the first of them.
    start: u64,
    truncated: bool,
}

/// The newest ones, if there are too many.
fn missed(
    connection: &Connection,
    interest: &Interest,
    mut cursor: Option<u64>,
    since_ms: Option<i64>,
) -> Result<Missed> {
    let mut missed = Missed { events: VecDeque::new(), start: 0, truncated: false };
    loop {
        let batch = batch(connection, interest, cursor, since_ms, PAGE)?;
        if missed.events.is_empty() {
            missed.start = batch.start;
        }
        missed.truncated |= batch.truncated;
        missed.events.extend(batch.events);
        while missed.events.len() > MOST_WAITING {
            missed.start = missed.events.pop_front().map_or(missed.start, |event| event.seq);
            missed.truncated = true;
        }
        if !batch.has_more {
            return Ok(missed);
        }
        cursor = Some(batch.cursor);
    }
}
