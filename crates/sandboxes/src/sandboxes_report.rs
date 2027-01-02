//! What the user hears about a sandbox after a look at it.

use std::sync::Arc;

use huxflux_kernel::Result;
use huxflux_store::{Store, Tx};

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_kind::SandboxKind,
    sandboxes_model::Sandbox,
    sandboxes_queries::{sandboxes, save},
    sandboxes_store,
};

pub(crate) const MAY_COST: &str = "It may still run and cost money.";

/// What a look found out.
pub(crate) struct Seen {
    pub(crate) is_running: bool,
    problem: Problem,
}

pub(crate) enum Problem {
    /// The one that is already known, if any.
    Same,
    Now(Option<String>),
}

impl Seen {
    pub(crate) fn new(is_running: bool, problem: Option<String>) -> Self {
        Self { is_running, problem: Problem::Now(problem) }
    }

    pub(crate) fn same(is_running: bool) -> Self {
        Self { is_running, problem: Problem::Same }
    }
}

/// Tells the user about sandboxes whose kind this hub doesn't have now, because nobody looks after those.
pub(crate) async fn report_unknown(store: &Store, kinds: &[Arc<dyn SandboxKind>]) -> Result<()> {
    let known: Vec<String> = kinds.iter().map(|kind| kind.name().to_owned()).collect();
    let all = store.read(sandboxes).await?;
    for one in all.into_iter().filter(|one| !known.contains(&one.kind)) {
        let why = format!("The plugin that made this sandbox isn't there or is off. {MAY_COST} Turn it on.");
        let seen = Seen::new(one.is_running, Some(why));
        report(store, one, seen, None).await?;
    }
    Ok(())
}

/// The user may have changed or removed it since.
pub(crate) async fn report(store: &Store, before: Sandbox, seen: Seen, since_ms: Option<i64>) -> Result<()> {
    let id = before.id;
    let work = move |tx: &mut Tx<'_>| {
        let Some(now) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
        let since = now.since_ms.filter(|_| now.is_running).or(Some(tx.now().as_millisecond()));
        let changed = Sandbox {
            is_running: seen.is_running,
            problem: match seen.problem {
                Problem::Same => now.problem.clone(),
                Problem::Now(problem) => problem,
            },
            since_ms: since_ms.or(since).filter(|_| seen.is_running),
            ..now.clone()
        };
        if changed == now { Ok(()) } else { save(tx, SandboxEvent::Checked, None, &changed) }
    };
    store.write(work).await
}
