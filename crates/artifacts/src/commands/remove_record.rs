use huxflux_commonartifacts::Right;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_store::Tx;

use crate::{
    artifacts_records_queries::rules,
    artifacts_records_store::{self as store, Saved},
    artifacts_visitor::{Visitor, not_allowed},
    commands::{
        add_record::tell,
        change_record::{found, refused},
    },
};

pub fn remove_record(
    tx: &mut Tx<'_>,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    record: &str,
) -> Result<()> {
    let (artifact, allowed) = visitor.find(tx.connection(), id)?;
    let rules = rules(tx.connection(), &artifact, collection)?;
    let known = found(tx, id, collection, record)?;
    if !allowed.key_lets(Right::Use) && !allowed.rights.has(Right::Write) {
        return Err(not_allowed());
    }
    rules.may_remove(allowed.actor(), known.kept()).map_err(refused)?;
    let gone = Saved { value: None, change: store::next_change(tx.connection(), id)?, ..known };
    store::change(tx.connection(), &gone, tx.now().as_millisecond())?;
    tell(tx, id, collection)
}

/// Forgets what was removed before then. Whoever hasn't heard of it by now loads everything again.
pub fn forget_removed_records(tx: &mut Tx<'_>, before_ms: i64) -> Result<()> {
    store::forget_removed(tx.connection(), before_ms)
}
