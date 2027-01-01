use huxflux_kernel::{LinkId, Result, harmless_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_bots_model::{Link, Person},
    access_bots_store,
    access_events::AccessEvent,
};

/// `person` is who the user is in the other system.
pub fn add_link(tx: &mut Tx<'_>, caller: Caller, system: &str, person: Person) -> Result<LinkId> {
    caller.require_user()?;
    let link = Link {
        id: LinkId::generate(),
        system: harmless_name(system),
        person: person.checked()?,
        created_at_ms: tx.now().as_millisecond(),
    };
    let id = link.id;
    access_bots_store::add_link(tx.connection(), &link)?;
    tx.publish(NewEvent::new(format!("link:{id}"), Some(caller.name()), &AccessEvent::LinkAdded(link))?)?;
    Ok(id)
}
