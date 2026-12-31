use std::time::Duration;

use futures_util::future::join_all;
use huxflux_access::rights;
use huxflux_files::Files;
use huxflux_kernel::{Error, ErrorKind, Result, Service};
use huxflux_store::Store;
use reqwest::{
    Client,
    header::{AUTHORIZATION, CONTENT_TYPE},
    redirect::Policy,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::{sync::broadcast::error::RecvError, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{
    commands::refresh::REQUEST_CHANGED,
    connections_a2a_http::MEDIA_TYPE,
    connections_a2a_model::task,
    connections_a2a_results::with_results,
    connections_callbacks_model::{Callback, wait_ms},
    connections_callbacks_store as store,
    connections_queries::progress,
};

const LONGEST_CALL: Duration = Duration::from_secs(10);
/// A computer that was asleep notices within this time that a call is due.
const LONGEST_SLEEP: Duration = Duration::from_mins(1);
/// Calls at the same time.
const MOST_AT_ONCE: u32 = 16;

/// Calls the addresses that outside agents want to be called at. What is due is in the database, so a restart
/// loses nothing. A receiver can get the same news twice.
pub struct CallbacksService {
    store: Store,
    files: Files,
    client: Client,
}

impl CallbacksService {
    pub fn new(store: Store, files: Files) -> Result<Self> {
        // A redirect would take the news to an address that the user has not approved.
        let client = Client::builder().timeout(LONGEST_CALL).redirect(Policy::none()).user_agent("huxflux");
        Ok(Self { store, files, client: client.build().map_err(Error::internal)? })
    }

    /// Makes every call that is due. Returns when the next one is.
    pub async fn step(&self) -> Result<Option<i64>> {
        loop {
            let now_ms = self.store.clock.now().as_millisecond();
            let due = self.store.read(move |connection| store::due(connection, now_ms, MOST_AT_ONCE)).await?;
            if due.is_empty() {
                return self.store.read(store::next_due).await;
            }
            for told in join_all(due.into_iter().map(|one| self.tell(one))).await {
                told?;
            }
        }
    }

    async fn tell(&self, one: Callback) -> Result<()> {
        let (files, asked) = (self.files.clone(), one.clone());
        let news = self.store.read(move |connection| news(connection, &files, &asked)).await?;
        let (body, has_ended) = match news {
            News::Tell { body, has_ended } => (body, has_ended),
            News::NotAllowed => return self.store.write(move |tx| forget(tx.connection(), &one)).await,
            News::Removed => {
                return self
                    .store
                    .write(move |tx| store::remove_all_of(tx.connection(), one.connection))
                    .await;
            }
        };
        let is_told = self.call(&one, &body).await;
        self.store
            .write(move |tx| {
                let failures = if is_told { 0 } else { one.failures + 1 };
                let wait = wait_ms(failures);
                if has_ended && wait.is_none() {
                    return forget(tx.connection(), &one);
                }
                let due_at_ms = wait.map(|wait| tx.now().as_millisecond() + wait);
                store::plan(tx.connection(), &one, failures, due_at_ms)
            })
            .await
    }

    async fn call(&self, one: &Callback, body: &Value) -> bool {
        let mut request = self.client.post(one.url.clone()).body(body.to_string());
        request = request.header(CONTENT_TYPE, MEDIA_TYPE);
        if let Some(authorization) = one.proof.authorization() {
            request = request.header(AUTHORIZATION, authorization);
        }
        if let Some(token) = &one.proof.token {
            request = request.header("X-A2A-Notification-Token", token);
        }
        let failure = match request.send().await {
            Ok(answer) if answer.status().is_success() => return true,
            Ok(answer) => answer.status().to_string(),
            // Without the address, which can work like a password.
            Err(error) => error.without_url().to_string(),
        };
        tracing::info!("telling an outside agent about request {} failed: {failure}", one.request);
        false
    }

    async fn sleep(&self, next: Option<i64>) {
        let Some(next) = next else { return std::future::pending().await };
        let left = next.saturating_sub(self.store.clock.now().as_millisecond()).max(1);
        sleep(Duration::from_millis(left.unsigned_abs()).min(LONGEST_SLEEP)).await;
    }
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

#[async_trait::async_trait]
impl Service for CallbacksService {
    fn name(&self) -> &'static str {
        "callbacks"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before the first look, so that nothing falls in between.
        let mut events = self.store.subscribe();
        loop {
            let told = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                told = self.step() => told,
            };
            let next = told.unwrap_or_else(|error| {
                tracing::error!("calling outside agents failed: {error}");
                Some(i64::MAX)
            });
            let changed = async {
                loop {
                    match events.recv().await {
                        Ok(event) if event.kind != REQUEST_CHANGED => {}
                        Err(RecvError::Closed) => return std::future::pending().await,
                        _ => return,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = self.sleep(next) => {}
                () = changed => {}
            }
        }
    }
}
