//! Opens a server of a hub in this computer's browser: `view 'huxflux://pair?…' [port]`. Without a port, it lists them.
//! With `localhost <workspace> [port…]` in its place, these ports of the workspace are at `localhost`, or all of them.
#![expect(clippy::print_stdout, reason = "it talks to a person")]

use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use huxflux_kernel::{Error, Result, Token, WorkspaceId};
use huxflux_tunnel::{App, Identity, Link};
use huxflux_viewer::{Chosen, Hub, LocalName, LocalhostStatus, Wanted, localhost};
use hyper::{Method, Request, client::conn::http1::handshake};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Answer {
    data: Running,
}

#[derive(Deserialize)]
struct Running {
    processes: Vec<Process>,
}

#[derive(Deserialize)]
struct Process {
    id: String,
    workspace: WorkspaceId,
    command: String,
    ports: Vec<Port>,
}

#[derive(Deserialize)]
struct Port {
    port: u16,
}

#[derive(Deserialize)]
struct Paired {
    token: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut words = std::env::args().skip(1);
    let link: Link = words.next().unwrap_or_default().parse()?;
    let hub = pair(link).await?;
    let word = words.next();
    if word.as_deref() == Some("localhost") {
        let workspace = words.next().unwrap_or_default().parse().map_err(Error::internal)?;
        return use_as_localhost(hub, workspace, words.filter_map(|word| word.parse().ok()).collect()).await;
    }
    let port = word.and_then(|word| word.parse::<u16>().ok());
    let Answer { data: Running { processes } } = hub.ask(Method::GET, "/v1/processes", &Value::Null).await?;
    for Process { id, workspace, command, ports } in processes {
        for found in ports {
            println!("{} {command} ({workspace})", found.port);
            if port != Some(found.port) {
                continue;
            }
            let wanted = Wanted { workspace, process: id, port: found.port, name: LocalName::Own };
            let (shown, link) = hub.show(wanted).await?;
            println!("Open {link}\nIt works once, for two minutes. Press Ctrl+C to end.");
            tokio::signal::ctrl_c().await?;
            return shown.close().await;
        }
    }
    println!("Add one of these ports to open it, with a new link.");
    Ok(())
}

async fn use_as_localhost(hub: Hub, workspace: WorkspaceId, ports: Vec<u16>) -> Result<()> {
    let chosen = if ports.is_empty() { Chosen::All } else { Chosen::Only(ports.into_iter().collect()) };
    let used = localhost(Arc::new(hub), workspace, chosen);
    println!("Any program and website on this computer can reach the ports until you press Ctrl+C.");
    let mut state = used.state();
    loop {
        println!("{:?}", state.status);
        for port in &state.ports {
            println!("  {} {} {:?}", port.port, port.name.as_deref().unwrap_or_default(), port.state);
        }
        if matches!(state.status, LocalhostStatus::Off { .. }) {
            return Ok(());
        }
        tokio::select! {
            next = used.next(&state) => state = next?,
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
    }
}

/// An app does this once and keeps its identity and token in the system's keychain.
async fn pair(Link { relay, hub, key, code }: Link) -> Result<Hub> {
    let identity = Identity::new(&Identity::generate()?)?;
    let http = reqwest::Client::new();
    let app = App { http, relay, hub, key, identity, session: None, pass: None };
    let (mut open, serving) = handshake(TokioIo::new(app.connect().await?)).await.map_err(Error::internal)?;
    tokio::spawn(serving);
    let content = Bytes::from(json!({ "code": code, "name": "view" }).to_string());
    let request = Request::post("/v1/clients/pair").header("host", "hub");
    let request = request.header("content-type", "application/json").body(Full::new(content));
    let answer = open.send_request(request.map_err(Error::internal)?).await.map_err(Error::internal)?;
    let content = answer.into_body().collect().await.map_err(Error::internal)?.to_bytes();
    let Ok(Paired { token }) = serde_json::from_slice(&content) else {
        return Err(Error::denied("not_paired", format!("The hub refused: {}", content.escape_ascii())));
    };
    Hub::new(app, &Token::from(token))
}
