//! Shows the user what a server in a workspace serves, at an address of its own. Only what the user opens.

mod previews_carried;
mod previews_door;
mod previews_events;
mod previews_headers;
mod previews_http;
mod previews_links;
mod previews_listener;
mod previews_model;
mod previews_network;
mod previews_proxy;
mod previews_service;
mod previews_state;
mod previews_upstream;

pub use previews_events::PreviewEvent;
pub use previews_http::routes;
pub use previews_model::{NewPreview, OpenedPreview, Preview, PreviewLink, PreviewReach};
pub use previews_service::PreviewsService;
pub use previews_state::Previews;
pub use previews_upstream::{OnMachines, Servers, Stream};
