use std::sync::{Arc, Mutex, PoisonError};

use huxflux_sdk as sdk;

use crate::{bindings_data::Result, bindings_hub::Hub};

/// Ports of a workspace at `localhost` of this device, until this is closed or the app ends.
#[derive(uniffi::Object)]
pub struct Localhost {
    localhost: sdk::Localhost,
    last: Mutex<Option<sdk::LocalhostState>>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LocalhostState {
    pub status: LocalhostStatus,
    /// By number. Those of the workspace, and those that were chosen.
    pub ports: Vec<LocalPort>,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum LocalhostStatus {
    Connecting,
    On,
    /// It goes on by itself once this is over.
    Away {
        code: String,
        text: String,
    },
    /// The end. Turning it on again is up to the user.
    Off {
        code: String,
        text: String,
    },
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LocalPort {
    pub port: u16,
    /// Of the program that listens there, such as `npm run dev`.
    pub name: Option<String>,
    pub state: PortState,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum PortState {
    /// `localhost` at the port `at` leads there.
    Forwarded {
        at: u16,
    },
    /// The workspace is on this computer, so `localhost` leads there without this.
    AlreadyHere,
    /// Another program on this device has the port `at`, and keeps it.
    Taken {
        at: u16,
        free: Option<u16>,
    },
    /// The system doesn't let this app have the port `at`, which is usual below 1024.
    NotAllowed {
        at: u16,
        free: Option<u16>,
    },
    NotChosen,
    /// Nothing listens there now.
    Waiting,
    TooMany,
}

#[uniffi::export]
impl Hub {
    /// Lets `localhost` on this device lead to ports of a workspace, at the same numbers. Without `ports`, to all of
    /// them, also those that open later. Only when the user asks for it.
    pub fn localhost(&self, workspace: &str, ports: Option<Vec<u16>>) -> Result<Arc<Localhost>> {
        let localhost = self.0.localhost(workspace, chosen(ports))?;
        Ok(Arc::new(Localhost { localhost, last: Mutex::default() }))
    }
}

#[uniffi::export]
impl Localhost {
    /// Returns the state now, and after that waits until it is another one. Fails with `localhost_off` at the end.
    pub async fn next(&self) -> Result<LocalhostState> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let next = match last {
            None => self.localhost.state(),
            Some(last) => self.localhost.next(last).await?,
        };
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(next.clone());
        Ok(next.into())
    }

    /// Replaces which ports are used. Without `ports`, all of them.
    pub async fn choose(&self, ports: Option<Vec<u16>>) -> Result<()> {
        Ok(self.localhost.choose(chosen(ports)).await?)
    }

    /// Puts a port of the workspace at the port `at` of this device, or tries the same one again.
    pub async fn put(&self, port: u16, at: u16) -> Result<()> {
        Ok(self.localhost.put(port, at).await?)
    }
}

fn chosen(ports: Option<Vec<u16>>) -> sdk::Chosen {
    ports.map_or(sdk::Chosen::All, |ports| sdk::Chosen::Only(ports.into_iter().collect()))
}

impl From<sdk::LocalhostState> for LocalhostState {
    fn from(sdk::LocalhostState { status, ports }: sdk::LocalhostState) -> Self {
        let status = match status {
            sdk::LocalhostStatus::Connecting => LocalhostStatus::Connecting,
            sdk::LocalhostStatus::On => LocalhostStatus::On,
            sdk::LocalhostStatus::Away { code, message } => LocalhostStatus::Away { code, text: message },
            sdk::LocalhostStatus::Off { code, message } => LocalhostStatus::Off { code, text: message },
        };
        Self { status, ports: ports.into_iter().map(Into::into).collect() }
    }
}

impl From<sdk::LocalPort> for LocalPort {
    fn from(sdk::LocalPort { port, name, state }: sdk::LocalPort) -> Self {
        let state = match state {
            sdk::PortState::Forwarded { at } => PortState::Forwarded { at },
            sdk::PortState::AlreadyHere => PortState::AlreadyHere,
            sdk::PortState::Taken { at, free } => PortState::Taken { at, free },
            sdk::PortState::NotAllowed { at, free } => PortState::NotAllowed { at, free },
            sdk::PortState::NotChosen => PortState::NotChosen,
            sdk::PortState::Waiting => PortState::Waiting,
            sdk::PortState::TooMany => PortState::TooMany,
        };
        Self { port, name, state }
    }
}
