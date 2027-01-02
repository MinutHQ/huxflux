use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_events::AgentEvent,
    agents_favourites::{FavouriteModels, checked},
    agents_favourites_store::save_favourites,
};

pub fn set_favourite_models(tx: &mut Tx<'_>, caller: Caller, favourites: FavouriteModels) -> Result<()> {
    caller.require_user()?;
    let favourites = checked(favourites)?;
    save_favourites(tx.connection(), &favourites)?;
    let event = AgentEvent::FavouriteModelsChanged(favourites);
    tx.publish(NewEvent::new("favourite_models", Some(caller.name()), &event)?)
}
