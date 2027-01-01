//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{LocalhostId, PreviewId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{previews_localhost_model::Localhost, previews_model::Preview};

/// What happened with previews of running servers, and with workspaces that are used as `localhost`.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PreviewEvent {
    /// A port of a running process can be opened in a browser.
    #[serde(rename = "preview.opened")]
    Opened(Preview),
    /// Its address no longer works.
    #[serde(rename = "preview.closed")]
    Closed { id: PreviewId },
    /// A device of the user has the ports of a workspace now.
    #[serde(rename = "localhost.opened")]
    LocalhostOpened(Localhost),
    /// It doesn't have them any more.
    #[serde(rename = "localhost.closed")]
    LocalhostClosed { id: LocalhostId },
}

impl Happened for PreviewEvent {}
