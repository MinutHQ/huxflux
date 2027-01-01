//! Opens a server of a hub in this computer's browser, from anywhere: `view 'huxflux://pair?…' [port]`. The link comes
//! from `huxflux remote`. Without a port, it lists the servers. Each run pairs a new app, which the hub then lists.
#![expect(clippy::print_stdout, reason = "it talks to a person")]

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use huxflux_kernel::{Error, Result, Token, WorkspaceId};
use huxflux_tunnel::{App, Identity, Link};
use huxflux_viewer::{Hub, LocalName, Wanted};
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
    let port = words.next().and_then(|word| word.parse::<u16>().ok());
    let hub = pair(link).await?;
    let Answer { data: Running { processes } } = hub.ask(Method::GET, "/v1/processes", &Value::Null).await?;
    for Process { id, workspace, command, ports } in processes {
        for found in ports {
            println!("{} {command}", found.port);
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
