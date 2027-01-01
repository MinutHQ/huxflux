use huxflux_commonartifacts::{Limits, Record, Sees, sha256};
use huxflux_kernel::{ArtifactId, Error, RecordId, Result};
use huxflux_store::{NewEvent, Tx};
use serde_json::Value;

use crate::{
    artifacts_events::ArtifactEvent,
    artifacts_records_queries::{rules, shown},
    artifacts_records_store::{self as store, Saved},
    artifacts_store::{Key, key_reused},
    artifacts_visitor::{USER, Visitor, not_allowed},
};

pub(crate) fn check_value(value: &Value) -> Result<()> {
    let most = Limits::default().record_bytes;
    if value.to_string().len() as u64 > most {
        let text = format!("A record has at most {} KB.", most >> 10);
        return Err(Error::invalid("too_large", text));
    }
    Ok(())
}

/// Says that something changed, but not what. Not everyone who hears it may see it.
pub(crate) fn tell(tx: &mut Tx<'_>, id: ArtifactId, collection: &str) -> Result<()> {
    tx.publish(NewEvent::new(
        format!("artifact:{id}"),
        None,
        &ArtifactEvent::DataChanged { collection: collection.into() },
    )?)
}

/// Also says whether it is new. The same `key` again returns the same record.
pub fn add_record(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    value: Value,
    key: &str,
) -> Result<(Record, bool)> {
    let (artifact, allowed) = visitor.find(tx.connection(), id)?;
    let rules = rules(tx.connection(), &artifact, collection)?;
    let actor = allowed.actor();
    rules.may_add(actor).map_err(|_| not_allowed())?;
    let key = Key { key: key.into(), is_for: sha256(value.to_string().as_bytes()) };
    if let Some((known, was_for)) = store::with_key(tx.connection(), id, collection, USER, &key.key)? {
        if was_for != key.is_for || !rules.may_see(actor, known.kept()) {
            return Err(key_reused());
        }
        return Ok((shown(known), false));
    }
    check_value(&value)?;
    if rules.one_per_person && store::has_one_of(tx.connection(), id, collection, USER)? {
        let text = "This person has added one already, by themselves or through an agent.";
        return Err(Error::conflict("one_per_person", text));
    }
    let most = Limits::default().records;
    if store::count(tx.connection(), id)? >= most {
        return Err(Error::conflict("too_many_records", format!("An artifact has at most {most} records.")));
    }
    let new = Saved {
        number: 0,
        id: RecordId::generate(),
        person: USER.into(),
        by_agent: actor.is_agent,
        only_own: rules.see == Sees::Own,
        value: Some(value),
        author: visitor.by(tx.connection(), id)?,
        changed_by: None,
        rev: 1,
        change: store::next_change(tx.connection(), id)?,
        created_at_ms: tx.now().as_millisecond(),
    };
    store::add(tx.connection(), id, collection, &new, Some(&key))?;
    tell(tx, id, collection)?;
    Ok((shown(new), true))
}
