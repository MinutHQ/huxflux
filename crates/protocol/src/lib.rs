//! Public message types. No logic and no I/O, so any client could be generated from this crate.

mod event;
mod runner;

pub use event::Event;
pub use runner::{
    COMMAND_DONE, COMMAND_FAILED, Hello, HubMessage, PROTOCOL_VERSION, RunnerCommand, RunnerEvent,
    RunnerMessage, RunningAgent,
};
