//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{importer_chats_model::ImportedChat, importer_model::Import};

/// What happened with an import.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ImportEvent {
    /// The one from the earlier version began, got further or ended.
    #[serde(rename = "import.changed")]
    Changed(Option<Import>),
    /// The user picked this chat, or it is here now, or it failed.
    #[serde(rename = "import.chat_changed")]
    ChatChanged(ImportedChat),
}

impl Happened for ImportEvent {}
