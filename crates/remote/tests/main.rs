//! What a hub remembers about its relay and the apps that use it. The connections of apps are tested in the hub.
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_key;
mod create_link;
mod outside;
mod pair_app;
mod set_outside;
mod sign_in;
mod support;
mod use_relay;
mod way;
