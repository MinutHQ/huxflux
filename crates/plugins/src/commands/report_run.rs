use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{plugins_id::PluginId, plugins_model::Run, plugins_reactions::apply, plugins_store};

/// `revision` is what was started.
pub(crate) fn report_run(tx: &mut Tx<'_>, id: &PluginId, revision: u64, run: Run) -> Result<()> {
    let Some(mut plugin) = plugins_store::plugin(tx.connection(), id)? else { return Ok(()) };
    if plugin.hear(revision, run) { apply(tx, &plugin) } else { Ok(()) }
}
