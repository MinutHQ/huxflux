//! The user's own Chrome on a machine, as the user connects it.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Asks for a [`ChromeState`].
pub const CHROME_STATE: &str = "chrome_state";
/// Asks for a [`ChromeCode`].
pub const CONNECT_CHROME: &str = "connect_chrome";
/// An event without content. The [`ChromeState`] may be another one.
pub const CHROME_CHANGED: &str = "chrome.changed";
pub const FORGET_CHROME: &str = "forget_chrome";

/// The hub's tool that says what an agent may use there. Agents aren't told about it: their machine asks as the agent,
/// with `{ "site": … }` for one that it wants to open.
pub const USE_SITE: &str = "use_site";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChromeState {
    /// The user never connected it, or took that back.
    #[default]
    NotSetUp,
    /// It was connected once, and isn't open now.
    Closed,
    Connected,
}

/// What the user needs to connect the extension in their Chrome with this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChromeCode {
    /// For the extension. It works once.
    pub code: String,
    /// Unix time in milliseconds.
    pub expires_at_ms: i64,
    /// Where the extension is on that machine, for "Load unpacked" in Chrome.
    pub extension: String,
}
