//! A temporary hub, a fake runner that talks to it over the real connection code, and shared test suites.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a failed test should stop here"
)]

mod api_client;
mod certificate_issuer;
mod chromium;
mod database;
mod fake_abilities;
pub mod fake_agent;
mod fake_hearing;
mod fake_prompt;
pub mod fake_saved;
mod fake_tools;
mod fake_work;
mod hub;
mod identity_provider;
mod knock;
mod phone;
mod port;
mod push_device;
mod releases;
mod runner;
mod secure_port;
mod service;
pub mod version_control;
mod web_addresses;
mod websites;

pub use api_client::{Client, Events, Frame};
pub use certificate_issuer::CertificateIssuer;
pub use chromium::Chromium;
pub use database::{copy_kept, keep, new_store};
pub use hub::{Hub, hub, hub_with_clock, hub_with_files};
pub use identity_provider::{Browser, IdentityProvider, RELAY_ID, RELAY_SECRET};
pub use knock::Knock;
pub use phone::{Phone, identity};
pub use port::Port;
pub use push_device::Device;
pub use releases::{Releases, archive};
pub use runner::Runner;
pub use secure_port::SecurePort;
pub use service::Service;
pub use web_addresses::WebAddresses;
pub use websites::Websites;
