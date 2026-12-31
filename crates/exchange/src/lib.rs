//! Exchanging artifacts with other systems over an open protocol. This hub is the home of its own artifacts there.

mod exchange_home_comments_http;
mod exchange_home_http;
mod exchange_home_visitor;
mod exchange_refused;
mod exchange_spaces;

pub use exchange_home_http::home_routes;
