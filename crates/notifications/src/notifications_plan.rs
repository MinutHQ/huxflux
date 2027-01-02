//! Compares what waits now with what was noticed before, and decides what each device is told and when.

use std::collections::BTreeSet;

use huxflux_access::clients;
use huxflux_kernel::{DeviceId, NotificationId, Result};
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    notifications_events::NotificationEvent,
    notifications_model::{
        Device, MAX_ATTEMPTS, Message, MessageState, TOGETHER_MS, is_wanted, next_attempt,
    },
    notifications_notice::{Content, Notice},
    notifications_queries::Current,
    notifications_store,
    notifications_way::Failure,
};

/// The user asked for it, so it isn't about anything that waits.
pub(crate) const TEST: &str = "test";
const KEEP_SENT_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Something to send, already saved as on its way.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) id: NotificationId,
    pub(crate) way: String,
    pub(crate) address: Value,
    pub(crate) content: Content,
}

/// False most of the time, and then nothing has to be written.
pub(crate) fn is_outdated(connection: &Connection, current: &[Current], now_ms: i64) -> Result<bool> {
    let keys: BTreeSet<&str> = current.iter().map(|one| one.notice.key.as_str()).collect();
    let known = notifications_store::known(connection)?;
    if known.len() != keys.len() || known.iter().any(|key| !keys.contains(key.as_str())) {
        return Ok(true);
    }
    let announced = notifications_store::announced(connection)?;
    if current.iter().any(|one| one.is_read && announced.contains(&one.notice.key)) {
        return Ok(true);
    }
    let is_due = notifications_store::next_due(connection)?.is_some_and(|due| due <= now_ms);
    Ok(is_due || !without_app(connection)?.is_empty())
}

/// Devices whose app may no longer use the hub.
fn without_app(connection: &Connection) -> Result<Vec<DeviceId>> {
    let clients: BTreeSet<_> = clients(connection)?.into_iter().map(|client| client.id).collect();
    let is_gone = |device: &Device| device.client.is_some_and(|client| !clients.contains(&client));
    let devices = notifications_store::devices(connection)?;
    Ok(devices.into_iter().filter(is_gone).map(|device| device.id).collect())
}

pub(crate) fn compare(tx: &mut Tx<'_>, current: &[Current]) -> Result<()> {
    for id in without_app(tx.connection())? {
        remove(tx, id)?;
    }
    let mut known = notifications_store::known(tx.connection())?;
    let announced = notifications_store::announced(tx.connection())?;
    let choices = notifications_store::choices(tx.connection())?;
    let devices = notifications_store::devices(tx.connection())?;
    for one in current {
        let key = &one.notice.key;
        if known.remove(key) {
            if one.is_read && announced.contains(key) {
                notifications_store::remove_about(tx.connection(), key)?;
            }
            continue;
        }
        notifications_store::know(tx.connection(), key)?;
        if !one.is_watched && !one.is_read && is_wanted(&choices, &one.notice) {
            devices.iter().try_for_each(|device| plan(tx, device.id, key))?;
        }
    }
    for key in known {
        notifications_store::forget(tx.connection(), &key)?;
        notifications_store::remove_about(tx.connection(), &key)?;
    }
    take_back_solved(tx)?;
    notifications_store::remove_sent(tx.connection(), tx.now().as_millisecond() - KEEP_SENT_MS)
}

/// With what else the device is about to be told, or shortly.
fn plan(tx: &Tx<'_>, device: DeviceId, key: &str) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let id = if let Some(message) = notifications_store::unsent_message(tx.connection(), device)? {
        message.id
    } else {
        add(tx, device, now_ms + TOGETHER_MS)?
    };
    notifications_store::add_about(tx.connection(), id, key)
}

pub(crate) fn add(tx: &Tx<'_>, device: DeviceId, due_at_ms: i64) -> Result<NotificationId> {
    let id = NotificationId::generate();
    let message = Message { id, device, state: MessageState::Planned, due_at_ms, attempts: 0 };
    notifications_store::save_message(tx.connection(), &message, tx.now().as_millisecond())?;
    Ok(id)
}

fn take_back_solved(tx: &Tx<'_>) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    for message in notifications_store::solved(tx.connection())? {
        let device = notifications_store::find_device(tx.connection(), message.device)?;
        // Also after a failed attempt, because it may have arrived all the same.
        if message.attempts > 0 && device.is_some_and(|device| device.can_take_back) {
            let state = MessageState::TakingBack;
            let message = Message { state, due_at_ms: now_ms, attempts: 0, ..message };
            notifications_store::save_message(tx.connection(), &message, now_ms)?;
        } else {
            notifications_store::remove_message(tx.connection(), message.id)?;
        }
    }
    Ok(())
}

/// Takes what is due. It counts as sent from now on, unless `settle` says otherwise.
pub(crate) fn claim(tx: &mut Tx<'_>, current: &[Current]) -> Result<Vec<Job>> {
    let (now, now_ms) = (tx.now(), tx.now().as_millisecond());
    let quiet = notifications_store::quiet_hours(tx.connection())?;
    let quiet_end = quiet.map(|hours| hours.end(now)).transpose()?.flatten();
    let mut jobs = Vec::new();
    for mut message in notifications_store::due(tx.connection(), now_ms)? {
        let content = if message.state == MessageState::TakingBack {
            Some(Content::TakeBack { id: message.id })
        } else if let Some(end) = quiet_end {
            message.due_at_ms = end.as_millisecond();
            notifications_store::save_message(tx.connection(), &message, now_ms)?;
            continue;
        } else {
            message.state = MessageState::Sending;
            content(tx.connection(), message.id, current)?
        };
        let (Some(content), Some(device)) =
            (content, notifications_store::find_device(tx.connection(), message.device)?)
        else {
            notifications_store::remove_message(tx.connection(), message.id)?;
            continue;
        };
        message.attempts += 1;
        notifications_store::save_message(tx.connection(), &message, now_ms)?;
        let address = notifications_store::address(tx.connection(), device.id)?;
        jobs.push(Job { id: message.id, way: device.way, address, content });
    }
    Ok(jobs)
}

/// As it is now, not as it was when the message was planned.
fn content(connection: &Connection, id: NotificationId, current: &[Current]) -> Result<Option<Content>> {
    let about = notifications_store::about(connection, id)?;
    if about.contains(TEST) {
        return Ok(Some(Content::test(id)));
    }
    let notices = current.iter().filter(|one| about.contains(&one.notice.key));
    Ok(Content::show(id, notices.map(|one| Notice::clone(&one.notice)).collect()))
}

pub(crate) fn settle(tx: &mut Tx<'_>, id: NotificationId, result: Result<(), Failure>) -> Result<()> {
    // The device was removed in the meantime.
    let Some(mut message) = notifications_store::find_message(tx.connection(), id)? else { return Ok(()) };
    let now_ms = tx.now().as_millisecond();
    let is_take_back = message.state == MessageState::TakingBack;
    let problem = match result {
        Ok(()) if is_take_back => {
            notifications_store::remove_message(tx.connection(), id)?;
            None
        }
        Ok(()) => {
            message.state = MessageState::Sent;
            notifications_store::save_message(tx.connection(), &message, now_ms)?;
            None
        }
        Err(Failure::Gone) => return remove(tx, message.device),
        Err(Failure::Skipped { message: reason }) => {
            tracing::info!("a notification was left out: {reason}");
            notifications_store::remove_message(tx.connection(), id)?;
            None
        }
        Err(Failure::Later { message: problem, after_ms }) if message.attempts < MAX_ATTEMPTS => {
            if !is_take_back {
                message.state = MessageState::Planned;
            }
            message.due_at_ms = now_ms + next_attempt(message.attempts, after_ms);
            notifications_store::save_message(tx.connection(), &message, now_ms)?;
            Some(problem)
        }
        Err(Failure::Later { message: problem, .. } | Failure::Refused { message: problem }) => {
            notifications_store::remove_message(tx.connection(), id)?;
            Some(problem)
        }
    };
    if notifications_store::save_problem(tx.connection(), message.device, problem.as_deref())? {
        let devices = notifications_store::devices(tx.connection())?;
        if let Some(device) = devices.into_iter().find(|device| device.id == message.device) {
            publish(tx, message.device, &NotificationEvent::DeviceChanged(device))?;
        }
    }
    Ok(())
}

/// It gets nothing more, also not what was planned already.
pub(crate) fn remove(tx: &mut Tx<'_>, id: DeviceId) -> Result<()> {
    if notifications_store::remove_device(tx.connection(), id)? {
        publish(tx, id, &NotificationEvent::DeviceRemoved {})?;
    }
    Ok(())
}

pub(crate) fn publish(tx: &mut Tx<'_>, id: DeviceId, happened: &NotificationEvent) -> Result<()> {
    tx.publish(NewEvent::new(format!("notification-device:{id}"), None, happened)?)
}
