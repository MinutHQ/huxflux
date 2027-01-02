//! Documents that several people and agents change at the same time. Knows nothing of hubs, people or files.

mod checking;
mod difference;
mod document;
mod page_checking;
mod page_document;
mod page_merge;
mod page_names;
mod page_nodes;
mod page_parts;
mod page_source;
mod page_tag;
mod place;

pub use checking::MOST_AT_ONCE;
pub use document::{Document, Kind, LARGEST, Peer, Received, merged};
