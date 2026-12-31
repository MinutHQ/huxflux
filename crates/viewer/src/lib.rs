//! Shows a preview of the hub on the device of an app, wherever that is. The later SDK of the apps uses it.

mod viewer_carry;
mod viewer_hub;
mod viewer_local;
mod viewer_shown;

pub use viewer_hub::{Hub, Outgoing};
pub use viewer_local::LocalName;
pub use viewer_shown::{Shown, Wanted};
