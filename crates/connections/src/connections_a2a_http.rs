use std::{collections::BTreeMap, time::Duration};

use axum::{
    Router,
    body::Bytes,
    extract::{Path, Query, State as Shared},
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use huxflux_access::OutsideAgent;
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, Result};
use huxflux_links::{end_link, link_of};
use serde_json::{Value, json};

use crate::{
    commands::{
        add_callback::add_callback,
        ask::ask,
        reply::{Said, reply},
        stop_request::stop_request,
    },
    connections_a2a_callbacks as callbacks,
    connections_a2a_card::{self as card, VERSION},
    connections_a2a_error::Refusal,
    connections_a2a_model::{Sent, Wanted, is_settled, read_state, task},
    connections_a2a_results::with_results,
    connections_a2a_stream::stream,
    connections_follow::{Desk, Held, NewsOf},
    connections_mcp_http::enter,
    connections_model::Progress,
    connections_queries::{listed, progress},
    connections_store::{Page, count},
};

/// Many clients give up on an answer after five minutes. Then they get the task as it is, and follow it.
const LONGEST_WAIT: Duration = Duration::from_mins(4);
/// Until the machine has stopped.
const STOP_WAIT: Duration = Duration::from_secs(10);
const MOST_LISTED: usize = 100;

pub(crate) const MEDIA_TYPE: &str = "application/a2a+json";

pub(crate) type Answer = Result<Response, Refusal>;

pub(crate) fn said(content: &Value) -> Response {
    ([(CONTENT_TYPE, MEDIA_TYPE)], content.to_string()).into_response()
}

pub(crate) fn routes() -> Router<Desk> {
    Router::new()
        .route("/.well-known/agent-card.json", get(card::public))
        .route("/a2a/extendedAgentCard", get(extended))
        .route("/a2a/message:send", post(send))
        .route("/a2a/message:stream", post(send_and_follow))
        .route("/a2a/link", delete(end_this_link))
        .route("/a2a/tasks", get(list))
        // `{id}:cancel` and `{id}:subscribe` are one part of the path.
        .route("/a2a/tasks/{id}", get(read).post(act))
        .route("/a2a/tasks/{id}/pushNotificationConfigs", get(callbacks::list).post(callbacks::add))
        .route(
            "/a2a/tasks/{id}/pushNotificationConfigs/{callback}",
            get(callbacks::read).delete(callbacks::remove),
        )
}

/// Who asks, if it speaks our version. A client that says nothing speaks an older one, says the standard.
pub(crate) async fn admit(
    desk: &Desk,
    headers: &HeaderMap,
    query: &BTreeMap<String, String>,
) -> Result<OutsideAgent, Refusal> {
    let me = enter(desk, headers).await?;
    let asked = headers.get("a2a-version").and_then(|version| version.to_str().ok());
    let asked = asked.or_else(|| query.get("A2A-Version").map(String::as_str)).unwrap_or_default();
    if asked.trim() == VERSION {
        return Ok(me);
    }
    let text = format!("This hub speaks A2A {VERSION}. Say so with `A2A-Version`.");
    Err(Refusal::standard("VERSION_NOT_SUPPORTED", &text))
}

type Asked = Query<BTreeMap<String, String>>;

pub(crate) fn find_id(text: &str) -> Result<OutsideRequestId, Refusal> {
    text.parse().map_err(|_| Refusal::standard("TASK_NOT_FOUND", "You have no such task."))
}

async fn extended(Shared(desk): Shared<Desk>, headers: HeaderMap, Query(query): Asked) -> Answer {
    let me = admit(&desk, &headers, &query).await?;
    let card = desk.read(me.id, move |connection| card::own(connection, &me.rights, &headers)).await?;
    Ok(said(&card))
}

/// The other system ends the link of this key. That needs no version of A2A, because it isn't part of it.
async fn end_this_link(Shared(desk): Shared<Desk>, headers: HeaderMap) -> Answer {
    let me = enter(&desk, &headers).await?.id;
    let end = desk.web.store.write(move |tx| {
        let missing = || Error::not_found("link_not_found", "This key belongs to no link.");
        let link = link_of(tx.connection(), me)?.ok_or_else(missing)?;
        end_link(tx, None, link)
    });
    end.await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn read_sent(body: &[u8]) -> Result<Sent> {
    serde_json::from_slice(body)
        .map_err(|error| Error::invalid("invalid_arguments", format!("The message is wrong: {error}")))
}

/// Carries out a message, and says which task it belongs to.
async fn carry_out(desk: &Desk, me: ConnectionId, sent: Sent) -> Result<OutsideRequestId> {
    let (key, wanted) = (sent.message.key(), sent.message.wanted()?);
    let (context, callback) = (sent.message.context()?, sent.configuration.task_push_notification_config);
    let callback = callback.map(callbacks::wanted).transpose()?;
    // With the address to call in the same transaction, so that no news falls in between.
    let id = desk.web.store.write(move |tx| {
        let id = match wanted {
            Wanted::New(new) => ask(tx, me, &new, Some(&key))?,
            Wanted::More { id, text, data, question, voice } => {
                let known = progress(tx.connection(), me, id)?.request;
                if context.is_some_and(|context| context != known.agent) {
                    return Err(Error::invalid("invalid_arguments", "This task has another `contextId`."));
                }
                let said = Said { text: &text, data: data.as_ref(), question, voice: &voice };
                reply(tx, me, id, &said, &key)?;
                id
            }
        };
        // Ended already if the message is repeated. Then the answer says all there is.
        let has_ended = progress(tx.connection(), me, id)?.state.has_ended();
        if let Some(callback) = callback.filter(|_| !has_ended) {
            add_callback(tx, me, id, &callback)?;
        }
        Ok(id)
    });
    id.await
}

async fn send(Shared(desk): Shared<Desk>, headers: HeaderMap, Query(query): Asked, body: Bytes) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let sent = read_sent(&body)?;
    // Without a free place, it is refused before it starts anything.
    let news = if sent.configuration.return_immediately {
        None
    } else {
        Some(NewsOf::new(&desk, me, Held::Answer)?)
    };
    let id = carry_out(&desk, me, sent).await?;
    if let Some(news) = news {
        desk.settled(news, me, id, LONGEST_WAIT, is_settled).await?;
    }
    Ok(said(&json!({ "task": whole(&desk, me, id).await? })))
}

async fn send_and_follow(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    body: Bytes,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let (sent, news) = (read_sent(&body)?, NewsOf::new(&desk, me, Held::Answer)?);
    let id = carry_out(&desk, me, sent).await?;
    stream(&desk, news, me, id).await
}

async fn read(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path(id): Path<String>,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    Ok(said(&whole(&desk, me, find_id(&id)?).await?))
}

async fn act(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path(id): Path<String>,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let (id, action) = id.split_once(':').unwrap_or((&id, ""));
    let id = find_id(id)?;
    let has_ended =
        desk.read(me, move |connection| Ok(progress(connection, me, id)?.state.has_ended())).await?;
    match action {
        "subscribe" if has_ended => {
            Err(Refusal::standard("UNSUPPORTED_OPERATION", "This task has ended. Nothing more will come."))
        }
        "subscribe" => stream(&desk, NewsOf::new(&desk, me, Held::Answer)?, me, id).await,
        "cancel" if has_ended => {
            Err(Refusal::standard("TASK_NOT_CANCELABLE", "This task has ended already."))
        }
        "cancel" => {
            // Stopping has to work without a free place, too.
            let news = NewsOf::new(&desk, me, Held::Answer).ok();
            desk.web.store.write(move |tx| stop_request(tx, me, id)).await?;
            if let Some(news) = news {
                desk.settled(news, me, id, STOP_WAIT, |progress| progress.state.has_ended()).await?;
            }
            Ok(said(&whole(&desk, me, id).await?))
        }
        _ => Err(Error::not_found("no_such_endpoint", "This hub has nothing at this address.").into()),
    }
}

async fn list(Shared(desk): Shared<Desk>, headers: HeaderMap, Query(query): Asked) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let (page, size) = (read_page(&query)?, query.get("pageSize"));
    let with_artifacts = query.get("includeArtifacts").is_some_and(|value| value == "true");
    let Some(page) = page else {
        let none = json!({ "tasks": [], "nextPageToken": "", "pageSize": 0, "totalSize": 0 });
        return Ok(said(&none));
    };
    let limit = size.map_or(Ok(MOST_LISTED / 2), |size| size.parse());
    let limit = limit.map_err(|_| wrong("pageSize"))?.clamp(1, MOST_LISTED);
    let files = desk.files.clone();
    let found = desk.read(me, move |connection| {
        let total = count(connection, me, &page)?;
        // One more, to know whether another page follows.
        let mut found = listed(connection, me, &Page { limit: limit + 1, ..page })?;
        let has_more = found.len() > limit;
        found.truncate(limit);
        let last = found.last().filter(|_| has_more);
        let next = last.map(|last| format!("{}.{}", last.request.changed_at_ms, last.request.id));
        let shown = |one: &Progress| {
            if with_artifacts { with_results(connection, &files, one) } else { Ok(task(one)) }
        };
        let tasks = found.iter().map(shown).collect::<Result<Vec<_>>>()?;
        Ok(json!({
            "nextPageToken": next.unwrap_or_default(), "pageSize": tasks.len(), "totalSize": total, "tasks": tasks,
        }))
    });
    Ok(said(&found.await?))
}

fn wrong(field: &str) -> Error {
    Error::invalid("invalid_arguments", format!("`{field}` is wrong."))
}

/// `None` if no task here can match.
fn read_page(query: &BTreeMap<String, String>) -> Result<Option<Page>> {
    let given = |name: &str| query.get(name).filter(|value| !value.is_empty());
    let mut page = Page { agent: given("contextId").cloned(), ..Page::default() };
    if let Some(name) = given("status") {
        let Some(state) = read_state(name) else { return Ok(None) };
        page.state = Some(state);
    }
    if let Some(at) = given("statusTimestampAfter") {
        let at: jiff::Timestamp = at.parse().map_err(|_| wrong("statusTimestampAfter"))?;
        page.since_ms = Some(at.as_millisecond());
    }
    if let Some(token) = given("pageToken") {
        let read = || {
            let (at_ms, id) = token.split_once('.')?;
            Some((at_ms.parse().ok()?, id.parse().ok()?))
        };
        page.after = Some(read().ok_or_else(|| wrong("pageToken"))?);
    }
    Ok(Some(page))
}

async fn whole(desk: &Desk, me: ConnectionId, id: OutsideRequestId) -> Result<Value> {
    let files = desk.files.clone();
    desk.read(me, move |connection| with_results(connection, &files, &progress(connection, me, id)?)).await
}
