//! Asks a code host right away, next to the queue, because somebody waits for the answer.

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, ErrorKind, PullId, Result};
use huxflux_store::{Store, Tx};
use tokio::time::timeout;

use crate::{
    pulls_code_hosts::CodeHosts,
    pulls_host::{Answer, CodeHost, HostCapability, HostError, HostErrorKind, Request},
    pulls_model::{PullRecord, pull_not_found},
    pulls_queue::save_limit,
    pulls_store,
};

pub(crate) const LONGEST_REQUEST: Duration = Duration::from_mins(1);

/// A pull request with its host.
pub(crate) struct Known {
    pub(crate) id: PullId,
    pub(crate) host: Arc<dyn CodeHost>,
    pub(crate) repository: String,
    pub(crate) number: u64,
    pub(crate) record: PullRecord,
}

pub(crate) async fn known(store: &Store, hosts: &CodeHosts, id: PullId) -> Result<Known> {
    let read = store.read(move |connection| pulls_store::pull(connection, id)).await?;
    let record = read.ok_or_else(pull_not_found)?;
    let host = hosts.all().into_iter().find(|one| one.describe().id == record.host);
    let host = host.ok_or_else(|| Error::conflict("unknown_code_host", "This code host is gone."))?;
    Ok(Known { id, host, repository: record.repository.clone(), number: record.number, record })
}

pub(crate) fn require(host: &Arc<dyn CodeHost>, capability: HostCapability) -> Result<()> {
    let about = host.describe();
    if about.capabilities.contains(&capability) {
        return Ok(());
    }
    Err(Error::conflict("unsupported", format!("{} can't do this from here.", about.name)))
}

pub(crate) async fn ask<T>(
    store: &Store,
    host: &Arc<dyn CodeHost>,
    request: Request,
    answer: impl Future<Output = Answer<T>>,
) -> Result<T> {
    send(store, host, request, answer).await?.map_err(refused)
}

/// A host that asked to wait is left alone, and what this costs counts.
pub(crate) async fn send<T>(
    store: &Store,
    host: &Arc<dyn CodeHost>,
    request: Request,
    answer: impl Future<Output = Answer<T>>,
) -> Result<std::result::Result<T, HostError>> {
    let id = host.describe().id;
    let (name, now_ms) = (id.clone(), store.clock.now().as_millisecond());
    let account = store.read(move |connection| pulls_store::account(connection, &name)).await?;
    if let Some(problem) = account.problem.filter(|one| one.code == "rate_limited")
        && account.wait_until_ms > now_ms
    {
        let kind = HostErrorKind::RateLimited { until_ms: Some(account.wait_until_ms) };
        return Ok(Err(HostError { kind, message: problem.message }));
    }
    let Ok(answer) = timeout(LONGEST_REQUEST, answer).await else {
        let message = "The code host took too long. Look there before you try again.".into();
        return Ok(Err(HostError { kind: HostErrorKind::Unavailable, message }));
    };
    if let Some(used) = answer.used {
        let limit = host.limit_of(request);
        store.write(move |tx: &mut Tx<'_>| save_limit(tx, &id, limit, used, false)).await?;
    }
    Ok(answer.result)
}

pub(crate) fn refused(HostError { kind, message }: HostError) -> Error {
    let of = match kind {
        HostErrorKind::NotFound => ErrorKind::NotFound,
        HostErrorKind::NotAllowed => ErrorKind::Denied,
        _ => ErrorKind::Conflict,
    };
    Error::new(of, kind.code(), message)
}
