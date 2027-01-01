use std::{pin::pin, sync::Arc, time::Duration};

use axum::{
    Extension, Json, Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket, rejection::WebSocketUpgradeRejection},
    },
    http::HeaderMap,
    response::Response,
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use huxflux_access::{Attempts, bearer};
use huxflux_kernel::{Error, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{HubMessage, RunnerMessage};
use huxflux_web::{Body, Command, Failed, Id, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use tokio::{sync::mpsc, time::timeout};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        hide_browser_warning::hide_browser_warning, pair_machine::pair_machine,
        remove_machine::remove_machine, rename_machine::rename_machine,
    },
    machines_accounts_http,
    machines_connection::{Channel, Ended, Listener, Timing, serve_runner},
    machines_live::Live,
    machines_model::Machine,
    machines_queries,
};

/// Messages that wait between the network and the hub, in each direction.
const QUEUE: usize = 256;

pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(remove))
        .routes(routes!(rename))
        .routes(routes!(hide_warning))
        .merge(machines_accounts_http::routes())
}

/// These need an `Extension` with the hub's `Attempts`.
pub fn open_routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(pair))
}

/// Looked at only after the token.
type Upgrade = Result<WebSocketUpgrade, WebSocketUpgradeRejection>;

/// `/v1/runner`, where machines connect with their own token.
pub fn runner_routes(listener: Arc<dyn Listener>, live: Live, timing: Timing) -> Router<Web> {
    let connect = async move |State(web): State<Web>, headers: HeaderMap, upgrade: Upgrade| {
        connect(web, listener, live, timing, &headers, upgrade).await
    };
    Router::new().route("/v1/runner", get(connect))
}

#[derive(Debug, Deserialize, ToSchema)]
struct PairMachine {
    code: String,
    name: String,
}

#[derive(Debug, Serialize, ToSchema)]
struct PairedMachine {
    id: MachineId,
    /// Shown only this once.
    token: String,
}

/// List the machines, whether they are connected, and the coding agents on them.
#[utoipa::path(get, path = "/v1/machines", tag = "machines",
    responses((status = 200, body = Snapshot<Vec<Machine>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Machine>>>, Failed> {
    web.read(machines_queries::machines).await
}

#[derive(Debug, Deserialize, ToSchema)]
struct MachineName {
    name: String,
}

/// Give a machine another name. Only people see it, so nothing on the machine changes.
#[utoipa::path(post, path = "/v1/machines/{id}/name", tag = "machines", params(("id" = MachineId, Path)),
    request_body = MachineName, responses((status = 204)))]
async fn rename(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<MachineId>,
    Body(MachineName { name }, command): Body<MachineName>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| rename_machine(tx, caller, id, &name)).await
}

/// Say that the user has seen the `browser_warning` in `access`. It is then gone for all machines and devices.
#[utoipa::path(post, path = "/v1/browser-warning/seen", tag = "machines", responses((status = 204)))]
async fn hide_warning(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| hide_browser_warning(tx, caller)).await
}

/// Take back a machine's access. What runs on it is not stopped.
#[utoipa::path(delete, path = "/v1/machines/{id}", tag = "machines", params(("id" = MachineId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<MachineId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_machine(tx, caller, id)).await
}

/// Get a token for a new machine with a pairing code.
#[utoipa::path(post, path = "/v1/machines/pair", tag = "machines", security(()),
    request_body = PairMachine, responses((status = 200, body = PairedMachine)))]
async fn pair(
    State(web): State<Web>,
    Extension(attempts): Extension<Arc<Attempts>>,
    Body(PairMachine { code, name }, _): Body<PairMachine>,
) -> Result<Json<PairedMachine>, Failed> {
    let (id, token) = attempts.limit(web.store.write(move |tx| pair_machine(tx, &code, &name))).await?;
    Ok(Json(PairedMachine { id, token }))
}

async fn connect(
    web: Web,
    listener: Arc<dyn Listener>,
    live: Live,
    timing: Timing,
    headers: &HeaderMap,
    upgrade: Upgrade,
) -> Result<Response, Failed> {
    let token = bearer(headers)?.to_owned();
    let machine =
        web.store.read(move |connection| machines_queries::authenticate(connection, &token)).await?.id;
    let upgrade = upgrade.map_err(|error| Error::invalid("websocket_expected", error.body_text()))?;
    // Taken here, so that a hub that is stopping also waits for a connection that has just started.
    let task = web.tasks.token();
    Ok(upgrade.on_upgrade(async move |socket| {
        let (sender, incoming) = mpsc::channel(QUEUE);
        let (outgoing, receiver) = mpsc::channel(QUEUE);
        let channel = Channel { incoming, outgoing };
        let served = serve_runner(web, listener, &live, machine, channel, timing);
        match while_carried(served, carry(socket, sender, receiver), timing.patience).await {
            Ok(ended) => tracing::info!(%machine, ?ended, "a machine disconnected"),
            Err(error) => tracing::error!(%machine, "a machine's connection failed: {error}"),
        }
        drop(task);
    }))
}

/// What still waits to be sent is dropped with the socket: it may be work for a machine that was just removed. Only a
/// refusal and a hub that is stopping say so first.
async fn while_carried(
    served: impl Future<Output = Result<Ended>>,
    carried: impl Future<Output = ()>,
    patience: Duration,
) -> Result<Ended> {
    let (mut served, mut carried) = (pin!(served), pin!(carried));
    tokio::select! {
        // So that nothing more is sent once it was removed.
        biased;
        ended = &mut served => {
            if matches!(ended, Ok(Ended::Refused(_) | Ended::Stopping)) {
                timeout(patience, carried).await.ok();
            }
            ended
        }
        () = &mut carried => served.await,
    }
}

/// Ends when either side does.
async fn carry(
    socket: WebSocket,
    incoming: mpsc::Sender<RunnerMessage>,
    mut outgoing: mpsc::Receiver<HubMessage>,
) {
    let (mut sink, mut stream) = socket.split();
    let receive = async {
        while let Some(Ok(message)) = stream.next().await {
            let Message::Text(text) = message else { continue };
            let sent = match serde_json::from_str(&text) {
                Ok(message) => incoming.send(message).await.is_ok(),
                Err(error) => {
                    tracing::warn!("a machine sent something unknown: {error}");
                    false
                }
            };
            if !sent {
                return;
            }
        }
    };
    let send = async {
        while let Some(message) = outgoing.recv().await {
            // Can't fail: these messages have no maps with keys that aren't text.
            let text = serde_json::to_string(&message).unwrap_or_default();
            if sink.send(Message::text(text)).await.is_err() {
                return;
            }
        }
        sink.close().await.ok();
    };
    tokio::select! { () = receive => {}, () = send => {} }
}
