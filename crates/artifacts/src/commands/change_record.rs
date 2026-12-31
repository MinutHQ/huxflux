use huxflux_commonartifacts::{Code, Record, Right};
use huxflux_kernel::{ArtifactId, Error, RecordId, Result};
use huxflux_store::Tx;
use serde_json::Value;

use crate::{
    artifacts_records_queries::{rules, shown},
    artifacts_records_store::{self as store, Saved},
    artifacts_visitor::{Visitor, not_allowed},
    commands::add_record::{check_value, tell},
};

fn missing() -> Error {
    Error::not_found("record_not_found", "There is no such record.")
}

pub(crate) fn refused(code: Code) -> Error {
    if code == Code::NotFound { missing() } else { not_allowed() }
}

pub(crate) fn found(tx: &Tx<'_>, id: ArtifactId, collection: &str, record: &str) -> Result<Saved> {
    let record: RecordId = record.parse().map_err(|_| missing())?;
    store::record(tx.connection(), id, collection, record)?.ok_or_else(missing)
}

pub struct RecordChange {
    pub record: String,
    /// The state that was changed.
    pub rev: u64,
    pub value: Value,
}

pub fn change_record(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    change: RecordChange,
) -> Result<Record> {
    let RecordChange { record, rev, value } = change;
    let (artifact, allowed) = visitor.find(tx.connection(), id)?;
    let rules = rules(tx.connection(), &artifact, collection)?;
    let known = found(tx, id, collection, &record)?;
    if !allowed.key_lets(Right::Use) {
        return Err(not_allowed());
    }
    rules.may_change(allowed.actor(), known.kept()).map_err(refused)?;
    check_value(&value)?;
    if known.rev != rev {
        return Err(Error::conflict("record_changed", "Someone has changed it. Load it again."));
    }
    let new = Saved {
        value: Some(value),
        changed_by: Some(visitor.by(tx.connection(), id)?),
        rev: rev + 1,
        change: store::next_change(tx.connection(), id)?,
        ..known
    };
    store::change(tx.connection(), &new, tx.now().as_millisecond())?;
    tell(tx, id, collection)?;
    Ok(shown(new))
}
