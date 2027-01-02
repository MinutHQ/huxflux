use std::convert::Infallible;

use axum::{
    Extension,
    extract::State,
    http::StatusCode,
    response::sse::{Event as Frame, KeepAlive, KeepAliveStream, Sse},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::{Stream, StreamExt, stream::unfold};
use huxflux_access::{clients, until_removed};
use huxflux_artifacts::Visitor;
use huxflux_kernel::{ArtifactId, DocumentId, Error, Result};
use huxflux_web::{Body, Failed, Id, Query, Sender, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    editing_connection::Connection,
    editing_desk::{Editing, Person},
    editing_model::{News, Opened, Opening, Seat},
};

/// How often something comes, even if nothing happens.
const KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(15);

/// These need an `Extension` with the hub's `Editing`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(open)).routes(routes!(change)).routes(routes!(point))
}

/// What the editor has from before, if it was connected already. All three, or none.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Before {
    document: Option<DocumentId>,
    editor: Option<String>,
    /// Loro's version vector, in base64.
    has: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct EditingChanges {
    document: DocumentId,
    editor: String,
    /// The JSON of Loro's `exportJsonUpdates`, without peer compression, as one text. Only what this editor did and the
    /// hub doesn't have.
    changes: String,
}

#[derive(Debug, Deserialize, ToSchema)]
struct EditingCursor {
    document: DocumentId,
    editor: String,
    /// Anything that the other editors understand, up to 1 KB. Missing if it is nowhere.
    cursor: Option<String>,
}

/// The first event is `open`, and the others are `news`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "only for the description")]
enum EditingEvent {
    Open(Opened),
    News(News),
}

fn number(editor: &str) -> Result<u64> {
    editor.parse().map_err(|_| Error::invalid("invalid_id", "An editor is a number."))
}

impl Before {
    fn read(self) -> Result<Opening> {
        let has = self.has.map(|has| BASE64_STANDARD.decode(has)).transpose();
        Ok(Opening {
            document: self.document,
            editor: self.editor.as_deref().map(number).transpose()?,
            has: has.map_err(|_| Error::invalid("unknown_version", "This isn't base64."))?,
        })
    }
}

/// Edit an artifact together with others, and hear what they do. The editor leaves when this connection ends.
#[utoipa::path(get, path = "/v1/artifacts/{id}/editing", tag = "artifacts",
    params(("id" = ArtifactId, Path), Before),
    responses((status = 200, body = EditingEvent, content_type = "text/event-stream")))]
async fn open(
    State(web): State<Web>,
    Extension(editing): Extension<Editing>,
    Extension(Sender(client)): Extension<Sender>,
    Id(artifact): Id<ArtifactId>,
    Query(before): Query<Before>,
) -> Result<Sse<KeepAliveStream<impl Stream<Item = Result<Frame, Infallible>>>>, Failed> {
    let all = web.store.read(clients).await?;
    let device = all.into_iter().find(|known| known.id.to_string() == client).map(|known| known.name);
    let person =
        Person { visitor: Visitor::USER, holder: client.clone(), device: device.unwrap_or_default() };
    let (opened, connection) = editing.open(person, artifact, before.read()?).await?;
    let stop = async move {
        tokio::select! {
            () = web.stop.cancelled() => {}
            () = until_removed(&web.store, client) => {}
        }
    };
    let first = Frame::default().event("open").json_data(opened).map_err(Error::internal)?;
    let rest = unfold(connection, next);
    let frames = futures_util::stream::iter([first]).chain(rest).map(Ok).take_until(Box::pin(stop));
    Ok(Sse::new(frames).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)))
}

async fn next(mut connection: Connection) -> Option<(Frame, Connection)> {
    let news = connection.next().await?;
    let frame = Frame::default().event("news").json_data(news).ok()?;
    Some((frame, connection))
}

/// Send what an editor did. Sending the same again is safe.
#[utoipa::path(post, path = "/v1/artifacts/{id}/editing/changes", tag = "artifacts",
    request_body = EditingChanges, params(("id" = ArtifactId, Path)), responses((status = 204)))]
async fn change(
    Extension(editing): Extension<Editing>,
    Extension(Sender(client)): Extension<Sender>,
    Id(artifact): Id<ArtifactId>,
    Body(wanted, _): Body<EditingChanges>,
) -> Result<StatusCode, Failed> {
    let seat = Seat { artifact, document: wanted.document, editor: number(&wanted.editor)? };
    editing.change(&client, &Visitor::USER, seat, wanted.changes).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Say where an editor is, for the others to see.
#[utoipa::path(post, path = "/v1/artifacts/{id}/editing/cursor", tag = "artifacts",
    request_body = EditingCursor, params(("id" = ArtifactId, Path)), responses((status = 204)))]
async fn point(
    Extension(editing): Extension<Editing>,
    Extension(Sender(client)): Extension<Sender>,
    Id(artifact): Id<ArtifactId>,
    Body(wanted, _): Body<EditingCursor>,
) -> Result<StatusCode, Failed> {
    let seat = Seat { artifact, document: wanted.document, editor: number(&wanted.editor)? };
    editing.point(&client, seat, wanted.cursor)?;
    Ok(StatusCode::NO_CONTENT)
}
