//! SQLite: one batching writer, snapshot reads, the event log and migrations.

mod clock;
mod database;
mod events;
mod migrations;
mod sealed_file;
mod vault;
mod writer;

pub use clock::Clock;
pub use database::{Store, StoreService, copy_database, forget_secrets, go_back_to};
pub use events::{
    Happened, NewEvent, Replay, current_seq, events_about, events_after, forget_events, last_event_ms,
    next_seq,
};
pub use migrations::Migration;
pub use sealed_file::SealedFile;
pub use writer::Tx;
