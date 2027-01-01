//! Gets new versions of Huxflux, checks who made them, and keeps them beside each other.

mod releases_programs;
mod releases_release;
mod releases_source;
mod releases_unpack;

pub use releases_programs::{Attempt, Order, Outcome, Programs};
pub use releases_release::{
    Channel, Note, Program, Release, running, running_program, running_text, target, trial,
};
pub use releases_source::{Key, Source};
pub use semver::Version;
