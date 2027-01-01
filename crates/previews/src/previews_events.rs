//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::PreviewId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::previews_model::Preview;

/// What happened with previews of running servers.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PreviewEvent {
    /// A port of a running process can be opened in a browser.
    #[serde(rename = "preview.opened")]
    Opened(Preview),
    /// Its address no longer works.
    #[serde(rename = "preview.closed")]
    Closed { id: PreviewId },
}

impl Happened for PreviewEvent {}
