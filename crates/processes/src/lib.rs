//! Says which programs run, who started them and where they listen. The operating system is the only source.

#![cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    allow(dead_code, clippy::needless_update, reason = "other systems can't be read yet")
)]

#[cfg(target_os = "linux")]
mod processes_helpers;
#[cfg(target_os = "linux")]
mod processes_linux;
#[cfg(target_os = "macos")]
mod processes_mac;
#[cfg(target_os = "macos")]
mod processes_mac_files;
mod processes_model;
mod processes_reader;
mod processes_sockets;
mod processes_stop;
mod processes_words;

pub use processes_model::{Hidden, Identity, Port, Program, Reach, Root};
pub use processes_reader::{Described, Reader};
pub use processes_sockets::Way;
pub use processes_stop::stop;

/// Every program inherits it, so one that was cut loose from who started it is still found. It gives no rights.
pub const MARK: &str = "HUXFLUX_STARTED_BY";
