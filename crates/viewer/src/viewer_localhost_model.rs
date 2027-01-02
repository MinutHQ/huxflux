//! What an app shows about the ports of a workspace on its device.

use std::collections::BTreeSet;

use serde::Deserialize;

/// Which ports of the workspace to use. The user decides that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// Also those that open later. An agent then decides which ports open on this device.
    All,
    Only(BTreeSet<u16>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalhostState {
    pub status: LocalhostStatus,
    /// By number. Those of the workspace, and those that were chosen.
    pub ports: Vec<LocalPort>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalhostStatus {
    Connecting,
    On,
    /// It goes on by itself once this is over. The ports stay with this app, and connections to them fail.
    Away {
        code: String,
        message: String,
    },
    /// The end. Turning it on again is up to the user. `code` is one of the hub's, or `closed`, `replaced` or
    /// `workspace_gone`.
    Off {
        code: String,
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPort {
    pub port: u16,
    /// Of the program that listens there, such as `npm run dev`.
    pub name: Option<String>,
    pub state: PortState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    /// `localhost` at the port `at` leads there. Another one than `port` only if the user put it there.
    Forwarded { at: u16 },
    /// The workspace is on this computer, so `localhost` leads there without this.
    AlreadyHere,
    /// Another program on this device has the port `at`. It keeps it. `free` was free a moment ago.
    Taken { at: u16, free: Option<u16> },
    /// The system of this device doesn't let this app have the port `at`, which is usual below 1024.
    NotAllowed { at: u16, free: Option<u16> },
    /// The user didn't choose it.
    NotChosen,
    /// Nothing listens there now.
    Waiting,
    /// This device has as many ports of this workspace as it can.
    TooMany,
}

/// What the hub tells.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub(crate) enum News {
    On { id: String, place: Option<Shown> },
    Ports { ports: Vec<OpenPort>, problem: Option<String> },
    Off { reason: String },
}

/// Where the machine shows a word, for whoever is on the same computer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Shown {
    pub(crate) port: u16,
    pub(crate) word: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct OpenPort {
    pub(crate) port: u16,
    pub(crate) name: String,
    pub(crate) reach: String,
}

impl Chosen {
    pub(crate) fn has(&self, port: u16) -> bool {
        match self {
            Self::All => true,
            Self::Only(ports) => ports.contains(&port),
        }
    }
}

impl OpenPort {
    /// A limited agent has a `localhost` of its own, which nobody else on its computer reaches.
    pub(crate) fn is_reached_from_its_computer(&self) -> bool {
        self.reach != "closed"
    }
}
