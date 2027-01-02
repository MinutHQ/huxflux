//! Takes everything that the hub keeps secret out of reports, and lets another process say that the hub can't start.

use std::{path::Path, sync::Arc};

use huxflux_blackbox::{About, Blackbox};
use huxflux_crashes::Here;
use huxflux_kernel::{Result, Service};
use huxflux_notifications::{Alarm, Ways, alarm};
use huxflux_push::{Email, HubKey, WebPush, Webhook};
use huxflux_releases::running_text;
use huxflux_store::{SealedFile, Store};
use jiff::Timestamp;
use rusqlite::Connection;
use serde_json::Value;
use tokio::{sync::broadcast::error::RecvError, task::spawn_blocking};
use tokio_util::sync::CancellationToken;

use crate::hub_ways::CONTACT;

const SAVED: [&str; 6] = [
    huxflux_profiles::SAVED_SECRETS,
    huxflux_plugins::SAVED_SECRETS,
    huxflux_notifications::SAVED_SECRETS,
    huxflux_remote::SAVED_SECRETS,
    huxflux_connections::SAVED_SECRETS,
    huxflux_exchange::SAVED_SECRETS,
];
/// Events about these can change who is told.
const TOPICS: [&str; 2] = ["notifications", "notification-device:"];

/// Until the program says where else they are.
pub(crate) fn here(home: &Path) -> Here {
    let blackbox = Blackbox::new(home, About::here(running_text()));
    Here { blackbox, log: None, secrets: Arc::new(secrets) }
}

fn secrets(connection: &Connection) -> Result<Vec<String>> {
    let mut secrets = Vec::new();
    for sql in SAVED {
        let mut statement = connection.prepare_cached(sql)?;
        for text in statement.query_map([], |row| row.get::<_, Option<String>>(0))? {
            text?.into_iter().for_each(|text| take_apart(text, &mut secrets));
        }
    }
    Ok(secrets)
}

fn take_apart(text: String, secrets: &mut Vec<String>) {
    match serde_json::from_str(&text) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => texts(value, secrets),
        _ => secrets.push(text),
    }
}

fn texts(value: Value, secrets: &mut Vec<String>) {
    match value {
        Value::String(text) => secrets.push(text),
        Value::Array(all) => all.into_iter().for_each(|one| texts(one, secrets)),
        Value::Object(all) => all.into_iter().for_each(|(_, one)| texts(one, secrets)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Not in the database, because that or its key can be what is broken.
fn saved_alarm(home: &Path) -> SealedFile {
    SealedFile::new(home.join("alarm.sealed"))
}

/// Keeps what is needed to tell the user that the hub can't start.
pub(crate) struct AlarmService {
    pub(crate) store: Store,
    pub(crate) home: std::path::PathBuf,
}

#[async_trait::async_trait]
impl Service for AlarmService {
    fn name(&self) -> &'static str {
        "alarm"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        let mut saved = None;
        loop {
            if let Err(error) = self.save(&mut saved).await {
                tracing::warn!("nobody could be told if the hub can't start: {error:#}");
            }
            loop {
                let event = tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    event = events.recv() => event,
                };
                match event {
                    Ok(event) if !TOPICS.iter().any(|topic| event.topic.starts_with(topic)) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => break,
                    Err(RecvError::Closed) => {
                        stop.cancelled().await;
                        return Ok(());
                    }
                }
            }
        }
    }
}

impl AlarmService {
    async fn save(&self, saved: &mut Option<Alarm>) -> anyhow::Result<()> {
        let now = self.store.read(alarm).await.map_err(|error| anyhow::anyhow!("{error}"))?;
        if saved.as_ref() != Some(&now) {
            let (file, text) = (saved_alarm(&self.home), serde_json::to_string(&now)?);
            spawn_blocking(move || file.write(&text)).await??;
            *saved = Some(now);
        }
        Ok(())
    }
}

/// For another process, when the hub in `home` can't start after this many tries. Says whether anyone was told.
pub async fn tell_that_the_hub_cannot_start(home: &Path, computer: &str, tries: u32) -> anyhow::Result<bool> {
    let file = saved_alarm(home);
    let Some(text) = spawn_blocking(move || file.read()).await?? else { return Ok(false) };
    let alarm: Alarm = serde_json::from_str(&text)?;
    let told = alarm.send(&ways(home).await, computer, tries, Timestamp::now()).await;
    told.map_err(|error| anyhow::anyhow!("{error}"))
}

/// All that still work, so that one broken key leaves the others.
async fn ways(home: &Path) -> Ways {
    let key =
        tokio::fs::read(home.join("push-key")).await.ok().and_then(|key| HubKey::new(&key, CONTACT).ok());
    let push = key.and_then(|key| WebPush::new(key).ok());
    let mut ways: Vec<Box<dyn huxflux_notifications::Way>> = Vec::new();
    ways.extend(push.map(|way| Box::new(way) as Box<_>));
    ways.extend(Webhook::new().ok().map(|way| Box::new(way) as Box<_>));
    ways.extend(Email::new(&[]).ok().map(|way| Box::new(way) as Box<_>));
    Ways::new(ways)
}
