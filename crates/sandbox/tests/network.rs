//! What a program can reach. `curl` stands for a program that knows about proxies, and a raw connection for one that
//! ignores them.

use std::sync::{Arc, Mutex};

use huxflux_protocol::Network;
use huxflux_sandbox::{Restricted, Rules, ToolsAddress};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use crate::support::{Machine, run};

/// Something on this machine that answers, and remembers what it was asked.
pub(crate) struct Server {
    pub(crate) port: u16,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let server = Self { port, heard: Arc::clone(&heard) };
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                let size = stream.read(&mut request).await.unwrap();
                heard.lock().unwrap().push(String::from_utf8_lossy(&request[..size]).into_owned());
                let answer = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nreached";
                stream.write_all(answer.as_bytes()).await.ok();
            }
        });
        server
    }

    pub(crate) fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }
}

fn with(mut restricted: Restricted, network: Network) -> Restricted {
    restricted.rules = Rules { network, ..Rules::default() };
    restricted
}

fn hosts(hosts: &[String]) -> Network {
    Network::Hosts(hosts.iter().map(|host| host.parse().unwrap()).collect())
}

#[tokio::test]
async fn a_listed_place_is_reached_through_the_proxy_only() {
    let (machine, server) = (Machine::new().await, Server::start().await);
    let port = server.port;
    let script = format!(
        "curl -s --noproxy '' http://localhost:{port}/a; echo; curl -sp --noproxy '' http://localhost:{port}/b; echo
         curl -s --noproxy '*' http://localhost:{port}/c || echo refused"
    );
    let output = run(with(machine.shell(&script), hosts(&[format!("localhost:{port}")]))).await;
    assert_eq!(output, "reached\nreached\nrefused\n");
    let heard = server.heard();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with("GET /a HTTP/1.1\r\n") && !heard[0].contains("Proxy"), "{heard:?}");
}

#[tokio::test]
async fn nothing_else_is_reached_in_any_way() {
    let (machine, server) = (Machine::new().await, Server::start().await);
    let port = server.port;
    let script = format!(
        "for host in localhost 127.0.0.1 127.1 0x7f000001 2130706433 [::1] [::ffff:127.0.0.1] 0.0.0.0; do
           curl -s -m 5 --noproxy '' http://$host:{port}/ -w ' %{{http_code}}\\n'
           curl -s -m 5 -p --noproxy '' http://$host:{port}/ -w ' %{{http_connect}}\\n'
           curl -s -m 5 --noproxy '*' http://$host:{port}/ && echo got-out
         done
         curl -s -m 5 --noproxy '' -H 'Host: listed.dev' http://127.0.0.1:{port}/ && echo
         python3 - <<'END'
import socket
for family, kind, place in [
    (socket.AF_INET, socket.SOCK_STREAM, ('127.0.0.1', {port})),
    (socket.AF_INET, socket.SOCK_STREAM, ('1.1.1.1', 443)),
    (socket.AF_INET, socket.SOCK_DGRAM, ('1.1.1.1', 53)),
    (socket.AF_INET, socket.SOCK_STREAM, ('169.254.169.254', 80)),
]:
    try:
        s = socket.socket(family, kind); s.settimeout(3); s.connect(place); s.send(b'x'); print('got-out', place)
    except OSError as error:
        print('closed', error)
try:
    print('got-out', socket.getaddrinfo('example.com', 443))
except OSError as error:
    print('closed', error)
END
         echo end"
    );
    for network in [Network::Nothing, Network::Everything, hosts(&["listed.dev".into()])] {
        let output = run(with(machine.shell(&script), network)).await;
        assert!(!output.contains("got-out") && !output.contains("reached"), "{output}");
        assert_eq!(output.matches("closed").count(), 5, "{output}");
        assert!(output.ends_with("end\n"), "{output}");
    }
    assert_eq!(server.heard(), Vec::<String>::new());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn sockets_of_the_machine_are_out_of_reach() {
    let machine = Machine::new().await;
    // One with a name but no file, which a separate view of the disk alone would not hide.
    let name = format!("\0huxflux-{}", std::process::id());
    let address = <std::os::unix::net::SocketAddr as std::os::linux::net::SocketAddrExt>::from_abstract_name(
        name.trim_start_matches('\0'),
    )
    .unwrap();
    let _listener = std::os::unix::net::UnixListener::bind_addr(&address).unwrap();
    let script = format!(
        "python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('\\0huxflux-{}')\"; ls ~/.huxflux/runner",
        std::process::id()
    );
    let output = machine.run(&script).await;
    assert!(output.contains("ConnectionRefusedError"), "{output}");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn of_the_hub_only_the_tools_are_reached() {
    let (machine, hub) = (Machine::new().await, Server::start().await);
    let port = hub.port;
    let script = format!(
        "ask() {{ curl -s -m 5 -o /dev/null -w '%{{http_code}} ' \"$@\"; }}
         curl -s -d '{{}}' -H 'Authorization: Bearer mine' -H 'Cookie: no' http://127.0.0.1:47129/v1/mcp; echo
         ask http://127.0.0.1:47129/v1/mcp
         ask -d '{{}}' http://127.0.0.1:47129/v1/agents
         ask -d '{{}}' --path-as-is http://127.0.0.1:47129/v1/mcp/../agents
         ask -d '{{}}' 'http://127.0.0.1:47129/v1/mcp?x'
         for host in localhost 127.0.0.1; do ask --noproxy '' http://$host:{port}/v1/agents; done"
    );
    let mut shell =
        with(machine.shell(&script), hosts(&[format!("localhost:{port}"), format!("127.0.0.1:{port}")]));
    shell.rules.hub = Some(("127.0.0.1".into(), port));
    let url = format!("http://127.0.0.1:{port}/v1/mcp").parse().unwrap();
    shell.tools = Some(ToolsAddress { url, http: reqwest::Client::builder().no_proxy().build().unwrap() });
    assert_eq!(run(shell).await, "reached\n405 404 404 404 403 403 ");
    let heard = hub.heard();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].starts_with("POST /v1/mcp ") && heard[0].contains("Bearer mine"), "{heard:?}");
    assert!(!heard[0].contains("no"), "{heard:?}");
}
