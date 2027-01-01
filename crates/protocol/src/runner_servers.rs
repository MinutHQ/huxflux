//! Connections of the hub to a server that somebody started in a workspace. The user asked for each of them.

use huxflux_kernel::WorkspaceId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub const FIND_SERVER: &str = "find_server";
pub const CONNECT_SERVER: &str = "connect_server";
/// Waits until there is something to read, but at most [`READ_WAIT_MS`].
pub const READ_STREAM: &str = "read_stream";
/// Answered once the server took it, so nothing piles up on the machine.
pub const WRITE_STREAM: &str = "write_stream";
pub const CLOSE_STREAM: &str = "close_stream";
/// Listens on this machine for a moment, so that an app can find out whether it runs on the same computer.
pub const SHOW_PLACE: &str = "show_place";

pub const READ_WAIT_MS: u64 = 20_000;
/// The most that is sent at once in either direction.
pub const LARGEST_PART: usize = 256 * 1024;

/// Content of `find_server`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindServer {
    pub workspace: WorkspaceId,
    /// The `id` of a [`RunningProcess`](crate::RunningProcess).
    pub process: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundServer {
    /// Who started it, in words of the runner. A server that takes its place later has the same.
    pub starter: String,
    pub name: String,
}

/// Content of `connect_server`. Fails unless whatever listens there was started by the same one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectServer {
    pub workspace: WorkspaceId,
    pub starter: String,
    pub port: u16,
}

/// Open until it is closed, or until the runner's connection ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStream {
    pub stream: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamPart {
    pub base64: String,
    /// Nothing comes after it.
    pub end: bool,
}

/// Content of `write_stream`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteStream {
    pub stream: u64,
    pub base64: String,
    /// Nothing comes after it. The server can still send.
    #[serde(default)]
    pub end: bool,
}

/// Whoever connects to this port of `127.0.0.1` and reads this word is on the machine, and in the same network there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ShownPlace {
    pub port: u16,
    pub word: String,
}

/// Without the content, because that is what the user looks at.
impl std::fmt::Debug for StreamPart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "StreamPart({} characters, end: {})", self.base64.len(), self.end)
    }
}

impl std::fmt::Debug for WriteStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "WriteStream({}, {} characters, end: {})", self.stream, self.base64.len(), self.end)
    }
}
