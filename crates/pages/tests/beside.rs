//! The browser next to our limits, as on a Mac. Everything that works in a restricted process works there too, and the
//! same pages get no further.

use huxflux_pages::Way;

const WAY: Way = Way::Beside { is_limited: false };

#[path = "both/commands.rs"]
mod commands;
#[path = "both/limits.rs"]
mod limits;
#[path = "both/live.rs"]
mod live;
