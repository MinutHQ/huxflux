//! An encrypted connection between an app and a hub, through something that neither has to trust.

#[cfg(not(target_family = "wasm"))]
mod tunnel_app;
#[cfg_attr(target_family = "wasm", path = "tunnel_crypto_web.rs")]
mod tunnel_crypto;
mod tunnel_identity;
mod tunnel_link;
mod tunnel_secure;
#[cfg(not(target_family = "wasm"))]
mod tunnel_sign_in;
#[cfg(not(target_family = "wasm"))]
mod tunnel_socket;

#[cfg(not(target_family = "wasm"))]
pub use tunnel_app::App;
pub use tunnel_identity::{Identity, PublicKey};
pub use tunnel_link::{Link, WayToHub};
pub use tunnel_secure::{Secured, accept, connect};
#[cfg(not(target_family = "wasm"))]
pub use tunnel_sign_in::{ConnectedHub, Session, SignIn, SignedIn, sign_in};
#[cfg(not(target_family = "wasm"))]
pub use tunnel_socket::{Bytes, Socket, bytes, dial, dial_as_hub};
