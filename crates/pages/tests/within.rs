//! The browser in a restricted process.

use huxflux_pages::Way;

const WAY: Way = Way::Inside;

#[path = "both/commands.rs"]
mod commands;
#[path = "both/limits.rs"]
mod limits;
#[path = "both/live.rs"]
mod live;
