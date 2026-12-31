use huxflux_commonartifacts::{Collection, Page, Record, RecordChanges};
use huxflux_kernel::{ArtifactId, Error, Result};
use jiff::Timestamp;
use rusqlite::Connection;

use crate::{
    artifacts_model::Artifact,
    artifacts_queries::manifest,
    artifacts_records_store::{self as store, Saved},
    artifacts_visitor::{Allowed, Visitor},
};

/// The most in one answer.
const MOST: usize = 200;

pub(crate) fn when(at_ms: i64) -> String {
    Timestamp::from_millisecond(at_ms).unwrap_or_default().to_string()
}

pub(crate) fn shown(saved: Saved) -> Record {
    Record {
        id: saved.id.to_string(),
        value: saved.value.unwrap_or_default(),
        by: saved.author,
        changed_by: saved.changed_by,
        rev: saved.rev,
        created_at: when(saved.created_at_ms),
    }
}

/// The rules of the newest version, which has to name the collection.
pub(crate) fn rules(connection: &Connection, artifact: &Artifact, collection: &str) -> Result<Collection> {
    let (manifest, _) = manifest(connection, artifact.id, artifact.version)?;
    let missing = || Error::not_found("collection_not_found", "The page has no such collection.");
    manifest.collection(collection).cloned().ok_or_else(missing)
}

fn asked(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
) -> Result<(Collection, Allowed)> {
    let (artifact, allowed) = visitor.find(connection, id)?;
    Ok((rules(connection, &artifact, collection)?, allowed))
}

fn number(cursor: &str) -> Result<i64> {
    cursor.parse().map_err(|_| Error::invalid("invalid_cursor", "This isn't from an earlier answer."))
}

/// The oldest first, as many as fit into one answer.
pub fn records(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    cursor: Option<&str>,
) -> Result<Page<Record>> {
    let (rules, allowed) = asked(connection, visitor, id, collection)?;
    let after = cursor.map(number).transpose()?;
    let found = store::records(connection, id, collection, after.unwrap_or(0), MOST)?;
    let next = (found.len() == MOST).then(|| found.last().map(|last| last.number.to_string())).flatten();
    let items = found.into_iter().filter(|one| rules.may_see(allowed.actor(), one.kept())).map(shown);
    let newest = store::changes(connection, id)?.0;
    Ok(Page { items: items.collect(), next, after: after.is_none().then(|| newest.to_string()) })
}

/// What changed since `after`, which is from an earlier answer.
pub fn record_changes(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    after: &str,
) -> Result<RecordChanges> {
    let (rules, allowed) = asked(connection, visitor, id, collection)?;
    let after = number(after)?;
    let (newest, oldest) = store::changes(connection, id)?;
    if !(oldest..=newest).contains(&after) {
        return Err(Error::not_found("changes_forgotten", "Load the records again."));
    }
    let found = store::changed(connection, id, collection, after, MOST)?;
    let until = if found.len() == MOST { found.last().map_or(newest, |last| last.change) } else { newest };
    let visible = found.into_iter().filter(|one| rules.may_see(allowed.actor(), one.kept()));
    let (changed, removed): (Vec<_>, Vec<_>) = visible.partition(|one| one.value.is_some());
    Ok(RecordChanges {
        changed: changed.into_iter().map(shown).collect(),
        removed: removed.into_iter().map(|one| one.id.to_string()).collect(),
        after: until.to_string(),
    })
}
