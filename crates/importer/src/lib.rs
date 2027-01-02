//! Moves what matters from the earlier version of Huxflux to this hub, and chats that the user had with a harness
//! outside of it. It only reads the data of both.

mod importer_events;
mod commands {
    pub(crate) mod import_chats;
    pub(crate) mod leave_out_chats;
    pub(crate) mod start_import;
}
mod importer_chats_http;
mod importer_chats_model;
mod importer_chats_queries;
mod importer_chats_service;
mod importer_chats_steps;
mod importer_chats_store;
mod importer_copy;
mod importer_earlier_store;
mod importer_folder;
mod importer_http;
mod importer_model;
mod importer_plan;
mod importer_preview;
mod importer_queries;
mod importer_running;
mod importer_service;
mod importer_steps;
mod importer_store;
mod importer_talk;
mod importer_tasks;

pub use commands::{
    import_chats::import_chats, leave_out_chats::leave_out_chats, start_import::start_import,
};
pub use importer_chats_model::{
    ChatImport, ChatState, ImportedChat, LeftOutChats, NewChats, PickedChat, SavedChat, SavedChats,
    WhichChats, WhichImported,
};
pub use importer_chats_queries::{chat_imports, imported_chats, saved_chats};
pub use importer_chats_service::ChatsService;
pub use importer_events::ImportEvent;
pub use importer_http::{Copies, routes};
pub use importer_model::{Counts, Import, ImportState, Kind, LeftOut, NewImport, Odd, Preview};
pub use importer_preview::preview;
pub use importer_queries::import;
pub use importer_running::Ports;
pub use importer_service::ImporterService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "importer",
        version: 1,
        sql: include_str!("../migrations/0001_importer.sql"),
    },
    huxflux_store::Migration {
        feature: "importer",
        version: 2,
        sql: include_str!("../migrations/0002_chats.sql"),
    },
    huxflux_store::Migration {
        feature: "importer",
        version: 3,
        sql: include_str!("../migrations/0003_together.sql"),
    },
    huxflux_store::Migration {
        feature: "importer",
        version: 4,
        sql: include_str!("../migrations/0004_code.sql"),
    },
];
