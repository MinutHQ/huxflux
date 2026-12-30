//! Sandboxes as containers. A container has no network: the only ways out are sockets, whose other ends the caller
//! holds.

mod docker_command;
mod docker_kind;

pub use docker_command::{LOGINS, Login};
pub use docker_kind::{Docker, Exits, Opened, Program};
