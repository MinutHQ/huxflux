//! Ports of this device. One that another program has is never taken from it.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::Duration,
};

use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpStream},
    time::timeout,
};

use crate::{viewer_localhost_model::PortState, viewer_localhost_model::Shown};

/// On the same device, somebody answers at once or nobody does.
const MOMENT: Duration = Duration::from_millis(500);
const TRIES: u16 = 20;
/// 80 then becomes 8080.
const ABOVE: u16 = 8000;

enum Refused {
    Taken,
    NotAllowed,
}

/// Only this device can reach these. `others` aren't suggested, because the workspace uses them itself.
pub(crate) async fn listen(port: u16, others: &[u16]) -> Result<Vec<TcpListener>, PortState> {
    let refused = match try_listen(port).await {
        Ok(listeners) => return Ok(listeners),
        Err(refused) => refused,
    };
    let free = free(port, others).await;
    Err(match refused {
        Refused::Taken => PortState::Taken { at: port, free },
        Refused::NotAllowed => PortState::NotAllowed { at: port, free },
    })
}

async fn try_listen(port: u16) -> Result<Vec<TcpListener>, Refused> {
    let both = [IpAddr::from(Ipv4Addr::LOCALHOST), IpAddr::from(Ipv6Addr::LOCALHOST)];
    for address in both {
        // On a Mac, one address can be taken from a program that listens at all of them, which then hears nothing more.
        if let Ok(Ok(_)) = timeout(MOMENT, TcpStream::connect((address, port))).await {
            return Err(Refused::Taken);
        }
    }
    let mut listeners = Vec::new();
    for address in both {
        match TcpListener::bind((address, port)).await {
            Ok(listener) => listeners.push(listener),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(Refused::NotAllowed),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => return Err(Refused::Taken),
            // Some devices have only one of the two.
            Err(error) => tracing::debug!("the port {port} can't be used at {address}: {error}"),
        }
    }
    if listeners.is_empty() { Err(Refused::Taken) } else { Ok(listeners) }
}

async fn free(port: u16, others: &[u16]) -> Option<u16> {
    let first = if port < 1024 { port + ABOVE } else { port.checked_add(1)? };
    for port in (first..=u16::MAX).take(TRIES.into()) {
        if !others.contains(&port) && try_listen(port).await.is_ok() {
            return Some(port);
        }
    }
    None
}

/// Whether the machine that shows this word is on the same computer as this app, and in the same network there.
pub(crate) async fn is_here(Shown { port, word }: &Shown) -> bool {
    let read = async {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).await?;
        let mut found = vec![0; word.len()];
        stream.read_exact(&mut found).await?;
        io::Result::Ok(found)
    };
    matches!(timeout(MOMENT, read).await, Ok(Ok(found)) if !word.is_empty() && found == word.as_bytes())
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    async fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn only_this_device_can_connect() {
        let listeners = listen(free_port().await, &[]).await.unwrap();
        assert!(listeners.iter().all(|one| one.local_addr().unwrap().ip().is_loopback()));
        assert_eq!(listeners[0].local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
    }

    #[tokio::test]
    async fn a_program_keeps_its_port_wherever_it_listens() {
        for address in ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0", "[::]:0"] {
            let Ok(theirs) = TcpListener::bind(address).await else { continue };
            let at = theirs.local_addr().unwrap().port();
            let refused = listen(at, &[]).await.unwrap_err();
            let PortState::Taken { at: taken, free: Some(free) } = refused else { panic!("{refused:?}") };
            assert!(taken == at && free > at, "{address}");
            listen(free, &[]).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_port_that_the_workspace_uses_is_not_suggested() {
        let theirs = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = theirs.local_addr().unwrap().port();
        let Err(PortState::Taken { free: Some(first), .. }) = listen(at, &[]).await else { panic!() };
        let Err(PortState::Taken { free, .. }) = listen(at, &[first]).await else { panic!() };
        assert_ne!(free, Some(first));
    }

    #[tokio::test]
    async fn only_who_finds_the_word_is_on_the_same_computer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                stream.write_all(b"word").await.unwrap();
            }
        });
        for (word, expected) in [("word", true), ("other", false), ("", false)] {
            assert_eq!(is_here(&Shown { port, word: word.into() }).await, expected, "{word}");
        }
        let nobody = free_port().await;
        assert!(!is_here(&Shown { port: nobody, word: "word".into() }).await);
    }
}
