use axum::{
    Extension, Json,
    extract::State,
    http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use huxflux_blackbox::{Diagnosis, last_lines};
use huxflux_kernel::{CrashId, Result};
use huxflux_policy::Caller;
use huxflux_web::{Command, Failed, Id, Reply, Snapshot, Web};
use tokio::task::spawn_blocking;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::delete_crash::delete_crash,
    crashes_model::{Crash, CrashSummary, Here},
    crashes_queries::{crash, crashes},
    crashes_store,
};

/// These need `require_client` and an `Extension` with `Here`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list)).routes(routes!(open, remove)).routes(routes!(diagnostics))
}

/// List the parts of Huxflux that ended unexpectedly, on every machine, the newest first.
///
/// Load it again after an event about `crash`.
#[utoipa::path(get, path = "/v1/crashes", tag = "crashes",
    responses((status = 200, body = Snapshot<Vec<CrashSummary>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<CrashSummary>>>, Failed> {
    web.read(crashes).await
}

/// Get a whole report, with the last lines of the log.
#[utoipa::path(get, path = "/v1/crashes/{id}", tag = "crashes", params(("id" = CrashId, Path)),
    responses((status = 200, body = Snapshot<Crash>)))]
async fn open(State(web): State<Web>, Id(id): Id<CrashId>) -> Result<Json<Snapshot<Crash>>, Failed> {
    web.read(move |connection| crash(connection, id)).await
}

/// Delete a report, also on the machine where it was saved.
#[utoipa::path(delete, path = "/v1/crashes/{id}", tag = "crashes", params(("id" = CrashId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(here): Extension<Here>,
    Id(id): Id<CrashId>,
    command: Command,
) -> Result<Reply, Failed> {
    let reply = web.run(command, move |tx| delete_crash(tx, caller, id)).await?;
    // Also if it is from another machine, whose runner can share this folder.
    let removed = spawn_blocking(move || here.blackbox.remove(id)).await.map_err(huxflux_kernel::Error::from);
    removed.map_err(Failed)?.map_err(|error| Failed(error.into()))?;
    Ok(reply)
}

/// Download one text file with what is known about problems: all reports, and the end of this computer's log.
///
/// The hub sends it to nobody. Tell the user to read it before they give it to someone.
#[utoipa::path(get, path = "/v1/diagnostics", tag = "crashes",
    responses((status = 200, body = String, content_type = "text/plain")))]
async fn diagnostics(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(here): Extension<Here>,
) -> Result<Response, Failed> {
    caller.require_user()?;
    let now_ms = web.store.clock.now().as_millisecond();
    let known = here.clone();
    let read = move |connection: &rusqlite::Connection| {
        let reports = crashes_store::crashes(connection)?.into_iter().map(|crash| crash.report);
        Ok((reports.collect::<Vec<_>>(), known.hide(connection)?))
    };
    let (reports, hide) = web.store.read(read).await?;
    let text = spawn_blocking(move || {
        let log = here.log.map(|log| last_lines(&log).0).unwrap_or_default();
        Diagnosis { about: &here.blackbox.about, now_ms, reports: &reports, log }.text(&hide)
    });
    let text = text.await.map_err(huxflux_kernel::Error::from)?;
    let headers = [
        (CONTENT_TYPE, "text/plain; charset=utf-8"),
        (CONTENT_DISPOSITION, "attachment; filename=\"huxflux-diagnostics.txt\""),
        (CACHE_CONTROL, "no-store"),
    ];
    Ok((headers, text).into_response())
}
