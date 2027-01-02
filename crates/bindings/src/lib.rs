//! The SDK for Swift and Kotlin. Nothing happens here but the change of types, so what it does is described there.

mod bindings_data;
mod bindings_hub;
mod bindings_localhost;
mod bindings_sdk;

pub use bindings_data::{
    Command, HubProblem, HubState, KeyStore, MoreText, Notification, Phone, UnsentEdit, Update,
    open_notification,
};
pub use bindings_hub::{Editing, Following, Hub, Preview, States, Transfer};
pub use bindings_localhost::{LocalPort, Localhost, LocalhostState, LocalhostStatus, PortState};
pub use bindings_sdk::{Sdk, SignIn, open_sdk};

uniffi::setup_scaffolding!("huxflux");
