use std::sync::Arc;

use tokio::sync::watch;

use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::DefaultBodyLimit,
    http::header::CONTENT_TYPE,
    middleware::{from_fn, from_fn_with_state},
};
use huxflux_access::{Attempts, require_client};
use huxflux_artifacts::Views;
use huxflux_connections::Outbound;
use huxflux_crashes::Here;
use huxflux_decisions::Deciders;
use huxflux_editing::Editing;
use huxflux_exchange::{Exchange, ask_home_first};
use huxflux_files::Files;
use huxflux_importer::Copies;
use huxflux_kernel::{Error, ErrorKind};
use huxflux_machines::{Listener, Live, Timing};
use huxflux_notifications::{Lookers, Ways};
use huxflux_plugins::Plugins;
use huxflux_previews::Previews;
use huxflux_pulls::CodeHosts;
use huxflux_releases::running_text;
use huxflux_remote::Remote;
use huxflux_sandboxes::Kinds;
use huxflux_tools::Tools;
use huxflux_updates::Updates;
use huxflux_web::{Failed, Problem, Web};
use huxflux_workspaces::Viewers;
use serde::Serialize;
use tower_http::cors::CorsLayer;
use utoipa::{
    Modify, OpenApi, ToSchema,
    openapi::{
        ContentBuilder, Ref, ResponseBuilder,
        security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
    },
};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{hub_artifact_keys::keep_to_artifacts, hub_described, hub_events};

/// A message to an agent can hold a long text, such as a log.
const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(OpenApi)]
#[openapi(
    info(title = "Huxflux hub", description = "Everything the official apps do goes through this API."),
    security(("token" = [])),
    components(schemas(Problem)),
    modifiers(&Common)
)]
struct Description;

struct Common;

impl Modify for Common {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let token = SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build());
        api.components.get_or_insert_default().add_security_scheme("token", token);
    }
}

fn described() -> (Router<Web>, Router<Web>, utoipa::openapi::OpenApi) {
    let (closed, closed_api) = OpenApiRouter::with_openapi(Description::openapi())
        .merge(huxflux_policy::routes())
        .merge(huxflux_access::routes(huxflux_files::keep_picture))
        .merge(huxflux_profiles::routes())
        .merge(huxflux_machines::routes())
        .merge(huxflux_crashes::routes())
        .merge(huxflux_sandboxes::routes())
        .merge(huxflux_workspaces::routes())
        .merge(huxflux_agents::routes())
        .merge(huxflux_usage::routes())
        .merge(huxflux_sites::routes())
        .merge(huxflux_workbench::routes())
        .merge(huxflux_previews::routes())
        .merge(huxflux_artifacts::routes().route_layer(from_fn(ask_home_first)))
        .merge(huxflux_exchange::routes())
        .merge(huxflux_editing::routes())
        .merge(huxflux_pulls::routes())
        .merge(huxflux_tasks::routes(huxflux_projects::may_start))
        .merge(huxflux_projects::routes())
        .merge(huxflux_decisions::routes())
        .merge(huxflux_placement::routes())
        .merge(huxflux_attention::routes())
        .merge(huxflux_notifications::routes())
        .merge(huxflux_plugins::routes())
        .merge(huxflux_remote::routes())
        .merge(huxflux_importer::routes())
        .merge(huxflux_updates::routes())
        .merge(hub_events::routes())
        .split_for_parts();
    let (open, open_api) = OpenApiRouter::new()
        .merge(huxflux_access::open_routes())
        .merge(huxflux_machines::open_routes())
        .merge(huxflux_files::routes())
        .routes(routes!(health))
        .split_for_parts();
    let mut api = closed_api.merge_from(open_api);
    hub_described::describe(api.components.get_or_insert_default());
    add_errors(&mut api);
    (closed, open, api)
}

/// Any request can fail, and always in the same form.
fn add_errors(api: &mut utoipa::openapi::OpenApi) {
    let problem = ContentBuilder::new().schema(Some(Ref::from_schema_name("Problem"))).build();
    let error = ResponseBuilder::new()
        .description("An error, with a code that doesn't change")
        .content("application/json", problem)
        .build();
    for path in api.paths.paths.values_mut() {
        let methods = [&mut path.get, &mut path.post, &mut path.put, &mut path.delete];
        for operation in methods.into_iter().flatten() {
            operation.responses.responses.insert("default".into(), error.clone().into());
        }
    }
}

/// The description of the API, in the `OpenAPI` format.
pub fn openapi() -> anyhow::Result<String> {
    Ok(described().2.to_pretty_json()?)
}

/// What requests need besides the database.
#[derive(Clone)]
pub(crate) struct Parts {
    pub(crate) hosts: CodeHosts,
    pub(crate) ways: Ways,
    pub(crate) deciders: Deciders,
    pub(crate) kinds: Kinds,
    pub(crate) plugins: Plugins,
    pub(crate) remote: Remote,
    /// Wrong pairing codes, wherever they come from.
    pub(crate) attempts: Arc<Attempts>,
    /// The machines that are connected.
    pub(crate) live: Live,
    /// Servers in workspaces that are open in a browser.
    pub(crate) previews: Previews,
    /// Artifacts that are open in a browser.
    pub(crate) views: Views,
    /// Artifacts on other servers.
    pub(crate) exchange: Exchange,
    /// The way to addresses of other systems.
    pub(crate) outbound: Outbound,
    /// Artifacts that people edit at the moment.
    pub(crate) editing: Editing,
    /// Reports about crashes on this computer.
    pub(crate) here: Here,
    /// For what an import from the earlier version reads.
    pub(crate) copies: Copies,
    /// The chats that the user is looking at.
    pub(crate) lookers: Lookers,
    /// Other versions of Huxflux.
    pub(crate) updates: Updates,
    /// Whether clients hear what agents do now.
    pub(crate) tells_doing: watch::Receiver<bool>,
}

pub(crate) fn routes(
    web: Web,
    listener: Arc<dyn Listener>,
    timing: Timing,
    tools: Arc<Tools>,
    files: Files,
    parts: Parts,
) -> Router {
    let (closed, open, api) = described();
    // As text it takes a small part of the memory. Can't fail, as `openapi` shows in a test.
    let api = Bytes::from(api.to_json().unwrap_or_default());
    let api = async move || ([(CONTENT_TYPE, "application/json")], api);
    let not_found =
        async || Failed(Error::not_found("no_such_endpoint", "This hub has nothing at this address."));
    let wrong_method = async || {
        Failed(Error::new(ErrorKind::Invalid, "wrong_method", "This address doesn't support this method."))
    };
    closed
        .route_layer(from_fn_with_state(web.clone(), require_client))
        .merge(open)
        .route("/v1/openapi.json", axum::routing::get(api))
        .merge(huxflux_machines::runner_routes(listener, parts.live.clone(), timing))
        .merge(huxflux_agents::machine_routes())
        .merge(huxflux_tools::routes(tools))
        .merge(huxflux_connections::routes(&web, &files, parts.outbound))
        .merge(huxflux_exchange::home_routes(&web))
        .merge(huxflux_artifacts::view_routes())
        .fallback(not_found)
        .method_not_allowed_fallback(wrong_method)
        .layer(Extension(parts.hosts))
        .layer(Extension(parts.ways))
        .layer(Extension(parts.deciders))
        .layer(Extension(parts.kinds))
        .layer(Extension(parts.plugins))
        .layer(Extension(parts.remote))
        .layer(Extension(parts.attempts))
        .layer(Extension(parts.views))
        .layer(Extension(parts.exchange))
        .layer(Extension(parts.editing))
        .layer(Extension(parts.previews))
        .layer(Extension(parts.copies))
        .layer(Extension(parts.updates))
        .layer(Extension(parts.here))
        .layer(Extension(Viewers::default()))
        .layer(Extension(parts.lookers))
        .layer(Extension(parts.live))
        .layer(Extension(files))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(from_fn(keep_to_artifacts))
        // Safe for any website, because a browser never adds a token by itself.
        .layer(CorsLayer::permissive())
        .with_state(web)
}

#[derive(Debug, Serialize, ToSchema)]
struct Health {
    version: String,
    /// What came after the first version, so a client can hide what this hub can't do. A hub without the field has none.
    features: Vec<Feature>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Feature {
    /// `/v1/import/chats` and the chats of a machine.
    ImportChats,
}

/// Check that the hub answers, and learn what it can do.
#[utoipa::path(get, path = "/v1/health", tag = "hub", security(()),
    responses((status = 200, body = Health)))]
async fn health() -> Json<Health> {
    Json(Health { version: running_text().into(), features: vec![Feature::ImportChats] })
}
