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

/// The oldest first, as many as fit into one answer. An empty one is the end.
pub fn records(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    cursor: Option<&str>,
) -> Result<Page<Record>> {
    let (rules, allowed) = asked(connection, visitor, id, collection)?;
    let newest = store::changes(connection, id)?.0;
    let after = cursor.is_none().then(|| newest.to_string());
    let mut from = cursor.map(number).transpose()?.unwrap_or(0);
    loop {
        let (found, can_be_more) = store::records(connection, id, collection, from)?;
        from = found.last().map_or(from, |last| last.number);
        let visible = found.into_iter().filter(|one| rules.may_see(allowed.actor(), one.kept()));
        let items: Vec<_> = visible.map(shown).collect();
        if !items.is_empty() || !can_be_more {
            return Ok(Page { items, next: can_be_more.then(|| from.to_string()), after });
        }
    }
}

/// What changed since `after`, which is from an earlier answer. If nothing did, there is no more for now.
pub fn record_changes(
    connection: &Connection,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    after: &str,
) -> Result<RecordChanges> {
    let (rules, allowed) = asked(connection, visitor, id, collection)?;
    let mut after = number(after)?;
    let (newest, oldest) = store::changes(connection, id)?;
    if !(oldest..=newest).contains(&after) {
        return Err(Error::not_found("changes_forgotten", "Load the records again."));
    }
    loop {
        let (found, can_be_more) = store::changed(connection, id, collection, after)?;
        after = found.last().filter(|_| can_be_more).map_or(newest, |last| last.change);
        let visible = found.into_iter().filter(|one| rules.may_see(allowed.actor(), one.kept()));
        let (changed, removed): (Vec<_>, Vec<_>) = visible.partition(|one| one.value.is_some());
        if !changed.is_empty() || !removed.is_empty() || !can_be_more {
            return Ok(RecordChanges {
                changed: changed.into_iter().map(shown).collect(),
                removed: removed.into_iter().map(|one| one.id.to_string()).collect(),
                after: after.to_string(),
            });
        }
    }
}
