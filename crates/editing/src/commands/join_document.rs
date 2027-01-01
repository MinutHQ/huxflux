use huxflux_artifacts::{Visitor, user_here};
use huxflux_commonartifacts::By;
use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{editing_model::Opening, editing_open::Open, editing_store as store};

/// Lets somebody edit, and returns as which editor and whom others see. They go on as the same one as before if they
/// can, because changes that they made without a connection are in its name.
pub(crate) fn join_document(
    tx: &mut Tx<'_>,
    open: &Open,
    visitor: &Visitor,
    holder: &str,
    opening: &Opening,
) -> Result<(u64, By)> {
    visitor.check_write(tx.connection(), open.artifact)?;
    let by = By { person: Some(user_here(tx.connection(), open.artifact)?), agent: visitor.agent.clone() };
    store::mark_used(tx.connection(), open.artifact, tx.now().as_millisecond())?;
    if let Some(known) = opening.editor.filter(|_| opening.document == Some(open.id))
        && store::holder(tx.connection(), open.artifact, known)?.as_deref() == Some(holder)
    {
        return Ok((known, by));
    }
    let editor = store::next_editor(tx.connection(), open.artifact)?;
    store::add_editor(tx.connection(), open.artifact, editor, holder, &by)?;
    Ok((editor, by))
}
