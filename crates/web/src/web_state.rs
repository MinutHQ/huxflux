use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use huxflux_kernel::Result;
use huxflux_store::{Store, Tx, current_seq};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use utoipa::{
    ToSchema,
    openapi::{KnownFormat, ObjectBuilder, RefOr, Schema, SchemaFormat, Type},
};

use crate::{Command, Failed, web_command};

/// What endpoints work with.
#[derive(Clone)]
pub struct Web {
    pub store: Store,
    /// Ends connections that would otherwise stay open.
    pub stop: CancellationToken,
    /// Work that goes on after its request, such as a runner's connection. The hub waits for it.
    pub tasks: TaskTracker,
}

/// Follow the events after `seq` to keep `data` up to date.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Snapshot<T> {
    /// The number of the newest event that `data` includes.
    pub seq: u64,
    pub data: T,
}

/// The ID of what a command made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Created<T> {
    pub id: T,
}

/// The result of a command, or nothing.
#[derive(Clone, Debug)]
pub struct Reply(pub(crate) Value);

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        match self.0 {
            Value::Null => StatusCode::NO_CONTENT.into_response(),
            value => Json(value).into_response(),
        }
    }
}

impl Web {
    pub fn new(store: Store) -> Self {
        Self { store, stop: CancellationToken::new(), tasks: TaskTracker::new() }
    }

    pub async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<Json<Snapshot<T>>, Failed> {
        let read = self
            .store
            .read(|connection| Ok(Snapshot { seq: current_seq(connection)?, data: work(connection)? }));
        Ok(Json(read.await?))
    }

    /// For what isn't in the database. An event that comes meanwhile can be about something that `data` has already.
    pub async fn look<T>(
        &self,
        work: impl Future<Output = Result<T>> + Send,
    ) -> Result<Json<Snapshot<T>>, Failed> {
        let seq = self.store.read(current_seq).await?;
        Ok(Json(Snapshot { seq, data: work.await? }))
    }

    /// If the same command was already carried out, returns what it returned then.
    pub async fn run<T: Serialize>(
        &self,
        command: Command,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<Reply, Failed> {
        Ok(Reply(self.store.write(move |tx| web_command::once(tx, &command, work)).await?))
    }
}

/// Describes a body that is the content of a file. Without it, the description would say that it is a list of numbers.
pub struct Binary;

impl utoipa::PartialSchema for Binary {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl ToSchema for Binary {}
