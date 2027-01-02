//! Tells an address of an outside agent how its request stands, as A2A describes it.

use huxflux_access::rights;
use huxflux_files::Files;
use huxflux_kernel::{ErrorKind, Result};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    connections_a2a_http::MEDIA_TYPE,
    connections_a2a_model::task,
    connections_a2a_results::with_results,
    connections_callbacks_model::{Callback, wait_ms},
    connections_callbacks_service::Around,
    connections_callbacks_store as store,
    connections_outbound::{Failure, send},
    connections_queries::progress,
};

pub(crate) async fn tell_state(around: &Around, one: Callback) -> Result<()> {
    let (files, asked) = (around.files.clone(), one.clone());
    let news = around.store.read(move |connection| news(connection, &files, &asked)).await?;
    let (body, has_ended) = match news {
        News::Tell { body, has_ended } => (body, has_ended),
        News::NotAllowed => return around.store.write(move |tx| forget(tx.connection(), &one)).await,
        News::Removed => {
            return around.store.write(move |tx| store::remove_all_of(tx.connection(), one.connection)).await;
        }
    };
    let told = call(around, &one, &body).await;
    if let Err(failure) = told {
        // Without the address, which can work like a password.
        tracing::info!("telling an outside agent about request {} failed: {failure:?}", one.request);
    }
    around
        .store
        .write(move |tx| {
            let failures = if told.is_ok() { 0 } else { one.failures + 1 };
            let wait = wait_ms(failures);
            if has_ended && wait.is_none() {
                return forget(tx.connection(), &one);
            }
            let due_at_ms = wait.map(|wait| tx.now().as_millisecond() + wait);
            store::plan(tx.connection(), &one, failures, due_at_ms)
        })
        .await
}

async fn call(around: &Around, one: &Callback, body: &Value) -> Result<(), Failure> {
    let request = around.outbound.post(&one.url).map(|mut request| {
        request = request.header(CONTENT_TYPE, MEDIA_TYPE);
        if let Some(authorization) = one.proof.authorization() {
            request = request.header(AUTHORIZATION, authorization);
        }
        if let Some(token) = &one.proof.token {
            request = request.header("X-A2A-Notification-Token", token);
        }
        request.body(body.to_string())
    });
    send(request).await
}

enum News {
    Tell {
        body: Value,
        has_ended: bool,
    },
    /// The user has withdrawn this address since.
    NotAllowed,
    Removed,
}

/// The newest state, not each one in between. What the agents made comes only with the end.
fn news(connection: &Connection, files: &Files, one: &Callback) -> Result<News> {
    let rights = match rights(connection, one.connection) {
        Err(error) if error.kind() == ErrorKind::Denied => return Ok(News::Removed),
        rights => rights?,
    };
    if !rights.may_call(&one.url) {
        return Ok(News::NotAllowed);
    }
    let progress = progress(connection, one.connection, one.request)?;
    let has_ended = progress.state.has_ended();
    let task = if has_ended { with_results(connection, files, &progress)? } else { task(&progress) };
    Ok(News::Tell { body: json!({ "task": task }), has_ended })
}

fn forget(connection: &Connection, one: &Callback) -> Result<()> {
    store::remove(connection, one.request, &one.id)
}
