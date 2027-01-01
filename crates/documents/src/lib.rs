//! Documents that several people and agents change at the same time. Knows nothing of hubs, people or files.

mod checking;
mod difference;
mod document;

pub use checking::MOST_AT_ONCE;
pub use difference::merged;
pub use document::{Document, Kind, LARGEST, Peer, Received};
