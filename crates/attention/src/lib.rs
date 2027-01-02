//! "Needs you": everything that waits for the user, worked out from what other features have saved.

mod attention_answers;
mod attention_events;
mod attention_http;
mod attention_model;
mod attention_queries;
mod attention_service;
mod attention_sources;
mod attention_store;
mod attention_talk;
mod attention_work;

pub use attention_answers::{Answer, Choice, Input, Method, Takes};
pub use attention_events::AttentionEvent;
pub use attention_http::routes;
pub use attention_model::{Kind, Need};
pub use attention_queries::needs;
pub use attention_service::{AttentionService, CHANGED, Changes};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "attention",
    version: 1,
    sql: include_str!("../migrations/0001_since.sql"),
}];
