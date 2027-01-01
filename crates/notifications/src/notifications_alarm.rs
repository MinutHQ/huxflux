//! What another process needs to tell the user that the hub can't start: who to tell, and how.

use futures_util::future::join_all;
use huxflux_kernel::{NotificationId, Result};
use jiff::Timestamp;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    notifications_model::is_wanted,
    notifications_notice::{Content, Notice},
    notifications_quiet::{QuietHours, shown_time},
    notifications_store,
    notifications_way::Ways,
};

/// Saved while the hub works. It has the addresses of devices, which are secrets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    devices: Vec<Reached>,
    quiet_hours: Option<QuietHours>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Reached {
    way: String,
    address: Value,
}

/// Nobody is in it if the user doesn't want to hear about crashes.
pub fn alarm(connection: &Connection) -> Result<Alarm> {
    let choices = notifications_store::choices(connection)?;
    let example = Notice::crashed(String::new(), String::new(), String::new());
    if !is_wanted(&choices, &example) {
        return Ok(Alarm::default());
    }
    let devices = notifications_store::devices(connection)?.into_iter().map(|device| {
        Ok(Reached { address: notifications_store::address(connection, device.id)?, way: device.way })
    });
    let quiet_hours = notifications_store::quiet_hours(connection)?;
    Ok(Alarm { devices: devices.collect::<Result<_>>()?, quiet_hours })
}

impl Alarm {
    /// Says whether anyone was told. In quiet hours nobody is.
    pub async fn send(&self, ways: &Ways, computer: &str, tries: u32, now: Timestamp) -> Result<bool> {
        if self.quiet_hours.as_ref().map(|hours| hours.end(now)).transpose()?.flatten().is_some() {
            return Ok(false);
        }
        let id = NotificationId::generate();
        let at = shown_time(now.as_millisecond(), self.quiet_hours.as_ref().map(|hours| hours.zone.as_str()));
        let text =
            format!("{at}, after {tries} tries. Run `huxflux diagnose` on that computer to find out why.");
        let title = format!("Huxflux can't start on {computer}");
        let Some(content) = Content::show(id, vec![Notice::crashed(format!("alarm:{id}"), title, text)])
        else {
            return Ok(false);
        };
        let sent = join_all(self.devices.iter().map(async |device| {
            // Those of plugins are missing, because plugins run in the hub.
            let way = ways.find(&device.way).ok()?;
            way.send(&device.address, id, &content)
                .await
                .inspect_err(|failure| tracing::warn!("a device can't be told: {failure:?}"))
                .ok()
        }));
        Ok(sent.await.iter().any(Option::is_some))
    }
}
