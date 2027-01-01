//! "Needs you": everything that waits for the user, worked out from what other features have saved.

mod attention_events;
mod attention_http;
mod attention_model;
mod attention_queries;
mod attention_service;
mod attention_sources;

pub use attention_events::AttentionEvent;
pub use attention_http::routes;
pub use attention_model::{Kind, Need};
pub use attention_queries::needs;
pub use attention_service::{AttentionService, CHANGED, Changes};
