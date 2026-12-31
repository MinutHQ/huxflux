use std::net::SocketAddr;

use tokio::net::TcpSocket;

/// A port for a program that has to be told which one to use. It stays taken until this is dropped, or another test
/// could get it and hear requests that were meant for the program.
pub struct Port {
    pub address: SocketAddr,
    _held: Option<TcpSocket>,
}

impl Port {
    pub fn hold() -> Self {
        let socket = TcpSocket::new_v4().unwrap();
        // Lets the program listen on it too, because this socket never listens.
        socket.set_reuseaddr(true).unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let address = socket.local_addr().unwrap();
        // Other systems would refuse the port to the program as well.
        Self { address, _held: cfg!(target_os = "linux").then_some(socket) }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    #[tokio::test]
    async fn only_the_program_that_knows_the_port_gets_it() {
        let port = Port::hold();
        for _restart in 0..2 {
            assert!(TcpStream::connect(port.address).await.is_err(), "nobody listens");
            let program = TcpListener::bind(port.address).await.unwrap();
            TcpStream::connect(port.address).await.unwrap();
            drop(program);
            let other = TcpSocket::new_v4().unwrap();
            assert!(other.bind(port.address).is_err(), "it is still taken");
        }
    }
}
