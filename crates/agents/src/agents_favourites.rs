//! Models that the user wants to find first, the same on every device.

use huxflux_kernel::{Error, Result, check_name};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::agents_favourites_store;

const MOST: usize = 100;

/// In the user's order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FavouriteModels {
    pub models: Vec<FavouriteModel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub struct FavouriteModel {
    pub harness: String,
    /// The value of the harness's setting for the model. It can be gone by now: then don't show it, and keep it.
    pub model: String,
}

pub fn favourite_models(connection: &Connection) -> Result<FavouriteModels> {
    agents_favourites_store::favourites(connection)
}

/// Nothing says whether a model exists, because a harness only lists its models once it runs.
pub(crate) fn checked(FavouriteModels { models }: FavouriteModels) -> Result<FavouriteModels> {
    let mut checked: Vec<FavouriteModel> = Vec::new();
    for FavouriteModel { harness, model } in models {
        let one = FavouriteModel { harness: check_name(&harness)?.into(), model: check_name(&model)?.into() };
        if !checked.contains(&one) {
            checked.push(one);
        }
    }
    if checked.len() > MOST {
        return Err(Error::invalid("too_many_favourites", format!("Choose at most {MOST} models.")));
    }
    Ok(FavouriteModels { models: checked })
}
