use std::collections::BTreeMap;

use axum::{Extension, Json, Router, extract::State, http::HeaderMap, routing::get as on_get};
use huxflux_access::bearer;
use huxflux_kernel::{Account, AgentId, CredentialId, EntryId, Error, FetchId, RequestId, TurnId};
use huxflux_machines::authenticate;
use huxflux_policy::{Answer, Attempted, Caller};
use huxflux_profiles::AccessInfo;
use huxflux_protocol::{CredentialHeader, Handover};
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_access::{access, credential_on},
    agents_archive_http, agents_choices_http, agents_commands_http, agents_defaults_http,
    agents_model::{
        Agent, AgentFile, Entry, Message, NewAgent, NewMessage, Question, Settings, agent_not_found,
    },
    agents_moving_http, agents_naming_http, agents_queries, agents_reading_http, agents_secrets_http,
    agents_sessions::SwitchCost,
    agents_store, agents_tags_http,
    agents_usage::LimitChoice,
    agents_versions_http,
    commands::{
        answer_approval::answer_approval, answer_limit::answer_limit, answer_question::answer_question,
        cancel_message::cancel_message, change_harness::change_harness, create_agent::create_agent,
        fetch_file::fetch_file, send_message::send_message, set_settings::set_settings,
        stop_agent::stop_agent,
    },
};

const MAX_PAGE: u32 = 200;

pub fn routes() -> OpenApiRouter<Web> {
    agents_naming_http::routes()
        .merge(agents_archive_http::routes())
        .merge(agents_choices_http::routes())
        .merge(agents_defaults_http::routes())
        .merge(agents_secrets_http::routes())
        .merge(agents_versions_http::routes())
        .merge(agents_moving_http::routes())
        .merge(agents_reading_http::routes())
        .merge(agents_tags_http::routes())
        .merge(agents_commands_http::routes())
        .routes(routes!(list, create))
        .routes(routes!(get))
        .routes(routes!(send))
        .routes(routes!(stop))
        .routes(routes!(get_access))
        .routes(routes!(get_settings, change_settings))
        .routes(routes!(get_switch_cost, switch_harness))
        .routes(routes!(choose_at_limit))
        .routes(routes!(get_transcript))
        .routes(routes!(get_files, fetch))
        .routes(routes!(get_queue))
        .routes(routes!(get_questions))
        .routes(routes!(cancel))
        .routes(routes!(answer))
        .routes(routes!(answer_request))
}

/// For the program on a machine, which uses its own token.
pub fn machine_routes() -> Router<Web> {
    Router::new()
        .route("/v1/turns/{id}/handover", on_get(get_handover))
        .route("/v1/credentials/{id}/header", on_get(get_credential))
}

async fn get_handover(
    State(web): State<Web>,
    headers: HeaderMap,
    Id(id): Id<TurnId>,
) -> Result<Json<Handover>, Failed> {
    let token = bearer(&headers)?.to_owned();
    let read = web.store.read(move |connection| {
        let machine = authenticate(connection, &token)?;
        agents_queries::handover(connection, machine.id, id)
    });
    Ok(Json(read.await?))
}

async fn get_credential(
    State(web): State<Web>,
    headers: HeaderMap,
    Id(id): Id<CredentialId>,
) -> Result<Json<CredentialHeader>, Failed> {
    let token = bearer(&headers)?.to_owned();
    let read = web.store.read(move |connection| {
        let machine = authenticate(connection, &token)?;
        credential_on(connection, machine.id, id)
    });
    Ok(Json(read.await?))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Page {
    /// The `position` of the oldest entry you have. Without it, the newest entries are returned.
    before: Option<u64>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Which {
    /// Only those that the user has archived.
    #[serde(default)]
    archived: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
struct GiveAnswer {
    /// For a `permission`, `{"choice": …}` with the `optionId` of one of its choices. For a `form`, `{"content": {…}}`
    /// with its fields, or `{"content": null}` to decline.
    answer: Value,
}

#[derive(Debug, Deserialize, ToSchema)]
struct GetFile {
    /// From the agent's folder, or absolute. Files outside its workspace are refused.
    path: String,
}

#[derive(Debug, Deserialize, ToSchema)]
struct GiveApproval {
    answer: Answer,
}

#[derive(Debug, Deserialize, ToSchema)]
struct SwitchHarness {
    harness: String,
    /// Can also be another one of the same harness. Without it, an agent that keeps its harness keeps its account, and
    /// another harness gets its default.
    #[serde(default)]
    account: Option<Account>,
    /// For this harness, by ID or category, such as `model`. What was chosen for it before stays.
    #[serde(default)]
    settings: BTreeMap<String, Option<Value>>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct AnswerLimit {
    choice: LimitChoice,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct SwitchTo {
    /// Without it, the current one, such as before a change of model.
    harness: Option<String>,
    /// As in the change itself.
    account: Option<Account>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ChangeSettings {
    /// By ID or category, such as `model` or `mode`. `null` leaves a setting to the harness again.
    settings: BTreeMap<String, Option<Value>>,
}

/// List the agents and what they are doing. Archived ones are a list of their own.
#[utoipa::path(get, path = "/v1/agents", tag = "agents", params(Which),
    responses((status = 200, body = Snapshot<Vec<Agent>>)))]
async fn list(
    State(web): State<Web>,
    Query(which): Query<Which>,
) -> Result<Json<Snapshot<Vec<Agent>>>, Failed> {
    web.read(move |connection| agents_queries::agents_in_list(connection, which.archived)).await
}

/// Start a worker with its own workspace. Without a message, it waits for one.
#[utoipa::path(post, path = "/v1/agents", tag = "agents", request_body = NewAgent,
    responses((status = 200, body = Created<AgentId>)))]
async fn create(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewAgent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| match create_agent(tx, caller, new)? {
        Attempted::Done(id) => Ok(Created { id }),
        // Only agents need permission, and they don't use this API.
        Attempted::NotAllowed(_) => Err(Error::denied("not_allowed", "The policy doesn't allow this.")),
    })
    .await
}

/// Get one agent.
#[utoipa::path(get, path = "/v1/agents/{id}", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Agent>)))]
async fn get(State(web): State<Web>, Id(id): Id<AgentId>) -> Result<Json<Snapshot<Agent>>, Failed> {
    web.read(move |connection| {
        agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
        agents_queries::agent(connection, id)
    })
    .await
}

/// Send a message for the next turn, or into the running one.
#[utoipa::path(post, path = "/v1/agents/{id}/messages", tag = "agents", params(("id" = AgentId, Path)),
    request_body = NewMessage, responses((status = 200, body = Created<EntryId>)))]
async fn send(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<NewMessage>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: send_message(tx, caller, id, new)? })).await
}

/// End the current turn. Messages in the queue are kept, and the next one starts a new turn.
#[utoipa::path(post, path = "/v1/agents/{id}/stop", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn stop(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| stop_agent(tx, caller, id)).await
}

/// List the files that you asked for, newest first.
#[utoipa::path(get, path = "/v1/agents/{id}/files", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<AgentFile>>)))]
async fn get_files(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<AgentFile>>>, Failed> {
    web.read(move |connection| agents_queries::files(connection, id)).await
}

/// Get a file from the agent's machine, such as a report it wrote.
///
/// The event `agent.file_changed` says when it is here. Download it with its hash from `/v1/files`.
#[utoipa::path(post, path = "/v1/agents/{id}/files", tag = "agents", params(("id" = AgentId, Path)),
    request_body = GetFile, responses((status = 200, body = Created<FetchId>)))]
async fn fetch(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(GetFile { path }, command): Body<GetFile>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: fetch_file(tx, caller, id, &path)? })).await
}

/// Get what the agent can reach on its machine, in plain words too.
#[utoipa::path(get, path = "/v1/agents/{id}/access", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<AccessInfo>)))]
async fn get_access(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<AccessInfo>>, Failed> {
    web.read(move |connection| access(connection, id)).await
}

/// Get what the agent can be set to, such as its model or permission mode, and what was chosen.
#[utoipa::path(get, path = "/v1/agents/{id}/settings", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Settings>)))]
async fn get_settings(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Settings>>, Failed> {
    web.read(move |connection| agents_queries::settings(connection, id)).await
}

/// Choose settings, from the next turn on.
#[utoipa::path(post, path = "/v1/agents/{id}/settings", tag = "agents", params(("id" = AgentId, Path)),
    request_body = ChangeSettings, responses((status = 204)))]
async fn change_settings(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<ChangeSettings>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_settings(tx, caller, id, new.settings)).await
}

/// Find out how much a harness would have to read again after a change of harness, account or model.
///
/// Show it before the change. The harness's own instructions are not included.
#[utoipa::path(get, path = "/v1/agents/{id}/harness", tag = "agents",
    params(("id" = AgentId, Path), SwitchTo), responses((status = 200, body = Snapshot<SwitchCost>)))]
async fn get_switch_cost(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
    Query(SwitchTo { harness, account }): Query<SwitchTo>,
) -> Result<Json<Snapshot<SwitchCost>>, Failed> {
    web.read(move |connection| agents_queries::cost_of_change(connection, id, harness, account)).await
}

/// Continue with another harness or account from the next turn on. It gets the whole conversation.
#[utoipa::path(post, path = "/v1/agents/{id}/harness", tag = "agents", params(("id" = AgentId, Path)),
    request_body = SwitchHarness, responses((status = 204)))]
async fn switch_harness(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<SwitchHarness>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_harness(tx, caller, id, (&new.harness, new.account), new.settings))
        .await
}

/// Choose what an agent does that a usage limit holds up. Changing its harness continues it at once.
#[utoipa::path(post, path = "/v1/agents/{id}/usage-limit", tag = "agents", params(("id" = AgentId, Path)),
    request_body = AnswerLimit, responses((status = 204)))]
async fn choose_at_limit(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(answer, command): Body<AnswerLimit>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_limit(tx, caller, id, answer.choice)).await
}

/// Get what was said and done, newest first.
#[utoipa::path(get, path = "/v1/agents/{id}/transcript", tag = "agents",
    params(("id" = AgentId, Path), Page), responses((status = 200, body = Snapshot<Vec<Entry>>)))]
async fn get_transcript(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
    Query(page): Query<Page>,
) -> Result<Json<Snapshot<Vec<Entry>>>, Failed> {
    let limit = page.limit.unwrap_or(50).min(MAX_PAGE);
    web.read(move |connection| {
        agents_queries::agent(connection, id)?;
        agents_queries::transcript(connection, id, page.before, limit)
    })
    .await
}

/// List the messages that no turn has received yet, in the order in which they will be sent.
#[utoipa::path(get, path = "/v1/agents/{id}/queue", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<Message>>)))]
async fn get_queue(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<Message>>>, Failed> {
    web.read(move |connection| {
        agents_queries::agent(connection, id)?;
        agents_queries::waiting_messages(connection, id)
    })
    .await
}

/// List the questions that the agent is waiting for.
#[utoipa::path(get, path = "/v1/agents/{id}/questions", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<Question>>)))]
async fn get_questions(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<Question>>>, Failed> {
    web.read(move |connection| {
        agents_queries::agent(connection, id)?;
        agents_queries::open_questions(connection, id)
    })
    .await
}

/// Take a message out of the queue.
#[utoipa::path(post, path = "/v1/messages/{id}/cancel", tag = "agents", params(("id" = EntryId, Path)),
    responses((status = 204)))]
async fn cancel(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<EntryId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| cancel_message(tx, caller, id)).await
}

/// Allow or refuse exactly what an agent asked for, once. The agent gets a message about it.
#[utoipa::path(post, path = "/v1/approvals/{id}/answer", tag = "policy", params(("id" = RequestId, Path)),
    request_body = GiveApproval, responses((status = 204)))]
async fn answer_request(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RequestId>,
    Body(content, command): Body<GiveApproval>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_approval(tx, caller, id, content.answer)).await
}

/// Answer a question from an agent.
#[utoipa::path(post, path = "/v1/questions/{id}/answer", tag = "agents", params(("id" = RequestId, Path)),
    request_body = GiveAnswer, responses((status = 204)))]
async fn answer(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RequestId>,
    Body(content, command): Body<GiveAnswer>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_question(tx, caller, id, content.answer)).await
}
