//! What devices hear if the hub is away for too long. Somebody else has to send it, who can't read it.

use futures_util::future::join_all;
use huxflux_kernel::{NotificationId, Result};
use huxflux_store::Store;
use jiff::{SignedDuration, Timestamp};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    notifications_model::is_wanted,
    notifications_notice::{Content, Notice},
    notifications_store,
    notifications_way::Ways,
};

/// A little less than what each way promises.
const WORKS_FOR: SignedDuration = SignedDuration::from_mins(11 * 60 + 30);

/// The message that the hub is away, before it is.
pub struct Away {
    store: Store,
    ways: Ways,
    computer: String,
}

/// Each device that can be told, with whether the message can be taken back there.
struct Reached {
    way: String,
    address: Value,
    can_take_back: bool,
}

fn devices(connection: &Connection) -> Result<Vec<Reached>> {
    let devices = notifications_store::devices(connection)?.into_iter().map(|device| {
        let address = notifications_store::address(connection, device.id)?;
        Ok(Reached { way: device.way, address, can_take_back: device.can_take_back })
    });
    devices.collect()
}

impl Away {
    pub fn new(store: Store, ways: Ways, computer: String) -> Self {
        Self { store, ways, computer }
    }

    /// For a relay. Null if the user doesn't want to hear this, or has no device that can.
    pub async fn current(&self) -> Result<Value> {
        let id = NotificationId::generate();
        let title = format!("Can't reach Huxflux on {}", self.computer);
        let text = "It is off, asleep or offline. Agents there can't work until it is back.";
        let notice = Notice::away(format!("away:{id}"), title, text.into());
        let example = notice.clone();
        let found = self.store.read(move |connection| {
            let is_wanted = is_wanted(&notifications_store::choices(connection)?, &example);
            let devices = if is_wanted { devices(connection)? } else { Vec::new() };
            Ok((devices, notifications_store::quiet_hours(connection)?))
        });
        let (devices, quiet_hours) = found.await?;
        let Some(content) = Content::show(id, vec![notice]) else { return Ok(Value::Null) };
        let mut messages = Vec::new();
        for Reached { way, address, .. } in devices {
            // Those of plugins can be missing. One that is broken leaves the others.
            let prepared = self.ways.find(&way).and_then(|way| way.prepared(&address, id, &content));
            messages.extend(prepared.ok().flatten());
        }
        if messages.is_empty() {
            return Ok(Value::Null);
        }
        let now = self.store.clock.now();
        let until = now.checked_add(WORKS_FOR)?;
        let quiet = quiet_hours.map(|hours| hours.between(now, until)).transpose()?.unwrap_or_default();
        let in_ms = |(from, to): (Timestamp, Timestamp)| (from.as_millisecond(), to.as_millisecond());
        let quiet: Vec<_> = quiet.into_iter().map(in_ms).collect();
        Ok(json!({ "mark": id, "until_ms": until.as_millisecond(), "quiet": quiet, "messages": messages }))
    }

    /// The hub is back, so the message with this mark is no longer true.
    pub async fn told(&self, mark: &str) -> Result<()> {
        let id: NotificationId = mark.parse()?;
        let devices = self.store.read(devices).await?;
        let content = Content::TakeBack { id };
        join_all(devices.iter().filter(|device| device.can_take_back).map(async |device| {
            let Ok(way) = self.ways.find(&device.way) else { return };
            if let Err(failure) = way.send(&device.address, id, &content).await {
                tracing::debug!("a device still shows that the hub is away: {failure:?}");
            }
        }))
        .await;
        Ok(())
    }

    /// Whether an event about this can change who is told, or when.
    pub fn depends_on(topic: &str) -> bool {
        topic == "notifications" || topic.starts_with("notification-device:")
    }
}
