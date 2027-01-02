use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_favourites::{FavouriteModels, favourite_models},
    commands::set_favourite_models::set_favourite_models,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_favourites, change_favourites))
}

/// Get the models that the user wants to find first. Load them again after `favourite_models.changed`.
#[utoipa::path(get, path = "/v1/favourite-models", tag = "agents",
    responses((status = 200, body = Snapshot<FavouriteModels>)))]
async fn get_favourites(State(web): State<Web>) -> Result<Json<Snapshot<FavouriteModels>>, Failed> {
    web.read(favourite_models).await
}

/// Choose them, in this order. What you leave out is removed.
#[utoipa::path(put, path = "/v1/favourite-models", tag = "agents", request_body = FavouriteModels,
    responses((status = 204)))]
async fn change_favourites(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<FavouriteModels>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_favourite_models(tx, caller, new)).await
}
