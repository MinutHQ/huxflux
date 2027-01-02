//! Several logins of one harness on a machine. Huxflux says which one is meant, and never gets to see it.

use huxflux_kernel::{Account, AccountId, TerminalId};
use serde::{Deserialize, Serialize};

use crate::TerminalSize;

/// Runs the harness's own command for signing in, in a terminal without a workspace.
pub const OPEN_SIGN_IN: &str = "open_sign_in";
/// Runs the harness's own command for signing out, and answers when it has ended.
pub const SIGN_OUT: &str = "sign_out";
/// The harness has no command that signs out by itself.
pub const NO_SIGN_OUT: &str = "no_sign_out";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenSignIn {
    pub id: TerminalId,
    pub harness: String,
    pub account: Account,
    pub size: TerminalSize,
}

/// Never for the login that the user already had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignOut {
    pub harness: String,
    pub account: AccountId,
}
