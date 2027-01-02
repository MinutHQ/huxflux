//! Says that files changed. It knows nothing about version control.

mod watcher_folders;
mod watcher_tree;

pub use watcher_folders::{Watch, Watcher};
pub use watcher_tree::{Changed, Ignore, Reach, Tree};
