//! Shows a screen on this machine to clients, and lets one of them use it. Nothing here knows what is on it.

mod live_screens;
mod live_session;

pub use live_screens::{AT_ONCE, Screens};
pub use live_session::{CONTROL_LASTS, Inputs, LONGEST_WAIT, Session, Turn, VIEWER_LASTS};
