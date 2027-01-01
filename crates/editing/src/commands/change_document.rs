use huxflux_artifacts::Visitor;
use huxflux_documents::LARGEST;
use huxflux_kernel::{Error, Result};
use huxflux_store::Tx;

use crate::{editing_model::not_open, editing_open::Open, editing_store as store};

/// Takes what somebody did in their editor, and returns what everybody else gets. Empty if it was known already.
pub(crate) fn change_document(
    tx: &mut Tx<'_>,
    open: &mut Open,
    visitor: &Visitor,
    holder: &str,
    editor: u64,
    changes: &str,
) -> Result<Vec<u8>> {
    // Each time, because the user can take it back at any moment.
    visitor.check_write(tx.connection(), open.artifact)?;
    if store::holder(tx.connection(), open.artifact, editor)?.as_deref() != Some(holder) {
        return Err(not_open());
    }
    let before = open.document.size();
    let received = open.document.receive(changes, editor)?.passed_on;
    if received.is_empty() {
        return Ok(received);
    }
    let size = open.document.size();
    if size > LARGEST && size > before {
        let text = format!("A document can have up to {} MB.", LARGEST >> 20);
        return Err(Error::invalid("too_large_to_edit", text));
    }
    open.keep_change(tx, &received)?;
    store::mark_changed(tx.connection(), open.artifact, tx.now().as_millisecond())?;
    store::took_part(tx.connection(), open.artifact, editor)?;
    Ok(received)
}
