use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::tools_store;

/// For the feature whose tools these are, when the user wants or doesn't want them. A tool that is off costs nothing,
/// because agents aren't told about it. It applies from each agent's next turn, and to calls at once.
pub fn turn_tools(tx: &mut Tx<'_>, names: &[&str], on: bool) -> Result<()> {
    names.iter().try_for_each(|name| tools_store::set_off(tx.connection(), name, !on))
}
