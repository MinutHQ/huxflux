//! The port on this device where a browser finds a preview.

use std::{
    collections::HashSet,
    io,
    net::{Ipv4Addr, Ipv6Addr},
    sync::{Mutex, PoisonError},
};

use huxflux_kernel::{Error, Result};
use tokio::net::TcpListener;

const TRIES: usize = 16;

/// How the browser calls this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalName {
    /// A random name under `.localhost` for each preview, so none shares anything with another.
    #[default]
    Own,
    /// `127.0.0.1`, for browsers that don't know such names. Give each preview a web view that shares nothing.
    Ip,
}

/// Ports that had a preview. A page can still be open there, and would share its address with a later one.
#[derive(Debug, Default)]
pub(crate) struct Used(Mutex<HashSet<u16>>);

impl Used {
    fn take(&self, port: u16) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(port)
    }
}

/// Only this device can reach these, all at the same port.
pub(crate) async fn listen(used: &Used) -> Result<(u16, Vec<TcpListener>)> {
    // Kept until the end, or the system could offer the same port again.
    let mut refused = Vec::new();
    for _ in 0..TRIES {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = first.local_addr()?.port();
        let second = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await;
        // Otherwise a browser could go to another program, and give it the cookie.
        let is_taken = second.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::AddrInUse);
        if is_taken || !used.take(port) {
            refused.push(first);
            continue;
        }
        return Ok((port, std::iter::once(first).chain(second.ok()).collect()));
    }
    Err(Error::conflict("no_free_port", "There is no free port for a preview. Close one first."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_this_device_can_connect_and_no_port_is_taken_twice() {
        let used = Used::default();
        let (port, listeners) = listen(&used).await.unwrap();
        for listener in &listeners {
            let address = listener.local_addr().unwrap();
            assert!(address.ip().is_loopback() && address.port() == port, "{address}");
        }
        assert!(!used.take(port));
    }
}
