use huxflux_kernel::{RepositoryId, Result};
use huxflux_store::Tx;

use crate::{
    tasks_choice::{RepositoryChoice, Undecided},
    tasks_flow::{HUB, change, find},
    tasks_model::Fields,
};

/// For the hub itself, once it has looked. Does nothing if the task was changed or decided meanwhile.
/// Without a choice, the task needs no repository.
pub fn settle_repository(
    tx: &mut Tx<'_>,
    asked: &Undecided,
    repository: Option<RepositoryId>,
    choice: Option<RepositoryChoice>,
) -> Result<()> {
    let task = find(tx.connection(), asked.task)?;
    let Fields { title, text, link, .. } = &task.fields;
    let is_same = (title, text, link) == (&asked.title, &asked.text, &asked.link);
    if !is_same || task.fields.choice != Some(RepositoryChoice::Waiting) {
        return Ok(());
    }
    let fields = Fields { repository, choice, ..task.fields.clone() };
    change(tx, HUB, &task, fields).map(drop)
}
