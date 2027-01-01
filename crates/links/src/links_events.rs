use huxflux_kernel::LinkId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with linked systems, besides what `access` says.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum LinksEvent {
    /// Bots were added or removed, or the other system now knows the newest state. Load `/v1/links` again.
    #[serde(rename = "link.changed")]
    Changed { id: LinkId },
}

impl Happened for LinksEvent {}
