//! Finds the repository that a task belongs in: from what is known, then from a decider, or by asking.

mod placement_facts;
mod placement_flow;
mod placement_http;
mod placement_service;

pub use placement_flow::{Asked, Placed, place};
pub use placement_http::routes;
pub use placement_service::PlacementService;
