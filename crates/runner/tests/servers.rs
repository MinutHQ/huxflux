//! Connections to servers that agents started. Whose server answers has to be certain, also when somebody cheats.
#![cfg(unix)]

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{AgentId, Result};
use huxflux_protocol::{
    CLOSE_STREAM, CONNECT_SERVER, ConnectServer, FIND_SERVER, FindServer, FoundServer, READ_STREAM,
    SHOW_PLACE, ServerStream, ShownPlace, StreamPart, WRITE_STREAM, WriteStream,
};
use huxflux_testkit::Port;
use tokio::{
    io::AsyncReadExt,
    net::TcpStream,
    time::{Duration, sleep, timeout},
};

use crate::{
    limits::said,
    processes::{Place, in_background, server},
    support::{FULL, LIMITED, SOON},
};

/// Everybody serves a file with their own word.
async fn serve(place: &Place, agent: AgentId, word: &str, command: &str, port: u16) -> ConnectServer {
    let text = format!("shell echo {word} > word; {command} >/dev/null 2>&1 &");
    said(&place.machine, agent, &text).await;
    let process = place.until_serving(agent, port).await;
    let workspace = process.workspace;
    let wanted = FindServer { workspace, process: process.id, port };
    let found: FoundServer = place.ask(FIND_SERVER, &wanted).await.unwrap();
    assert_eq!(found.starter, format!("agent/{agent}"));
    ConnectServer { workspace, starter: found.starter, port }
}

async fn word(place: &Place, wanted: &ConnectServer) -> Result<String> {
    let ServerStream { stream } = place.ask(CONNECT_SERVER, wanted).await?;
    let base64 = STANDARD.encode("GET /word HTTP/1.0\r\n\r\n");
    place.ask::<()>(WRITE_STREAM, &WriteStream { stream, base64, end: false }).await?;
    let mut all = Vec::new();
    loop {
        let part: StreamPart = place.ask(READ_STREAM, &ServerStream { stream }).await?;
        all.extend(STANDARD.decode(part.base64).unwrap());
        if part.end {
            break;
        }
    }
    place.ask::<()>(CLOSE_STREAM, &ServerStream { stream }).await?;
    let text = String::from_utf8(all).unwrap();
    Ok(text.rsplit_once("\r\n\r\n").unwrap().1.trim().to_owned())
}

/// A server can need a moment until it listens again.
async fn until_word(place: &Place, wanted: &ConnectServer) -> String {
    let waiting = async {
        loop {
            match word(place, wanted).await {
                Ok(word) => return word,
                Err(error) => assert_eq!(error.code(), "server_not_found"),
            }
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn each_agent_with_limits_has_its_own_server_at_the_same_port() {
    let place = Place::new(LIMITED, |_| {}).await;
    let (one, two) = (place.machine.agent().await, place.machine.agent().await);
    let first = serve(&place, one, "one", &server(3000), 3000).await;
    let mark = said(&place.machine, one, "shell printenv HUXFLUX_STARTED_BY").await;
    let forged = format!("setsid env HUXFLUX_STARTED_BY={} {}", mark.lines().next().unwrap(), server(3000));
    let second = serve(&place, two, "two", &forged, 3000).await;
    assert_eq!(word(&place, &first).await.unwrap(), "one");
    assert_eq!(word(&place, &second).await.unwrap(), "two");

    let other = ConnectServer { workspace: second.workspace, ..first.clone() };
    assert_eq!(word(&place, &other).await.unwrap_err().code(), "server_not_found", "of another workspace");
    // Where the agent's own way out is.
    for port in [47128, 47129] {
        let inside = ConnectServer { port, ..first.clone() };
        assert_eq!(word(&place, &inside).await.unwrap_err().code(), "server_not_found");
    }
    let running = place.until_serving(one, 3000).await;
    place.stop(first.workspace, &running).await.unwrap();
    assert_eq!(word(&place, &first).await.unwrap_err().code(), "server_not_found", "never the other one");
    assert_eq!(word(&place, &second).await.unwrap(), "two");
}

#[tokio::test]
async fn without_limits_a_port_is_followed_only_to_the_same_agent() {
    let place = Place::new(FULL, |_| {}).await;
    let (one, two) = (place.machine.agent().await, place.machine.agent().await);
    let held = Port::hold();
    let port = held.address.port();
    let first = serve(&place, one, "one", &server(port), port).await;
    assert_eq!(word(&place, &first).await.unwrap(), "one");

    let running = place.until_serving(one, port).await;
    place.stop(first.workspace, &running).await.unwrap();
    assert_eq!(word(&place, &first).await.unwrap_err().code(), "server_not_found");
    let second = serve(&place, two, "two", &server(port), port).await;
    assert_eq!(word(&place, &second).await.unwrap(), "two");
    assert_eq!(
        word(&place, &first).await.unwrap_err().code(),
        "server_not_found",
        "somebody else has it now"
    );

    let running = place.until_serving(two, port).await;
    place.stop(second.workspace, &running).await.unwrap();
    said(&place.machine, one, &in_background(&server(port))).await;
    assert_eq!(until_word(&place, &first).await, "one", "it came back");
    drop(std::net::TcpListener::bind(("127.0.0.1", port)).unwrap_err());
}

#[tokio::test]
async fn a_program_that_nobody_here_started_is_never_reached() {
    let place = Place::new(FULL, |_| {}).await;
    let agent = place.machine.agent().await;
    said(&place.machine, agent, "shell true").await;
    // Such as another service of the user.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let workspace = place.workspace(agent).await;
    let wanted = ConnectServer { workspace, starter: format!("agent/{agent}"), port };
    assert_eq!(word(&place, &wanted).await.unwrap_err().code(), "server_not_found");
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "it doesn't even get a connection");
    for starter in ["", "agent", "root/1", "../agent"] {
        let wanted = ConnectServer { starter: starter.into(), ..wanted.clone() };
        assert_eq!(word(&place, &wanted).await.unwrap_err().code(), "invalid_input", "{starter}");
    }
}

#[tokio::test]
async fn streams_end_with_the_connection_of_the_machine() {
    let mut place = Place::new(FULL, |_| {}).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    let wanted = serve(&place, agent, "one", &server(port), port).await;
    let open: ServerStream = place.ask(CONNECT_SERVER, &wanted).await.unwrap();
    place.machine.cut().await;
    place.machine.reconnect();
    let read = async || place.ask::<StreamPart>(READ_STREAM, &open).await.unwrap_err();
    let waiting = async {
        while read().await.code() != "stream_closed" {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
    assert_eq!(word(&place, &wanted).await.unwrap(), "one");
}

#[tokio::test]
async fn whoever_is_on_the_same_computer_finds_a_word_there() {
    let place = Place::new(FULL, |_| {}).await;
    let shown: ShownPlace = place.ask(SHOW_PLACE, &()).await.unwrap();
    let mut read = String::new();
    let mut stream = TcpStream::connect(("127.0.0.1", shown.port)).await.unwrap();
    stream.read_to_string(&mut read).await.unwrap();
    assert!(read == shown.word && read.len() == 32, "{read}");
    let again: ShownPlace = place.ask(SHOW_PLACE, &()).await.unwrap();
    assert_ne!(again.word, shown.word, "nobody can know it before");
}
