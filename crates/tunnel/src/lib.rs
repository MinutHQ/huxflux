//! An encrypted connection between an app and a hub, through something that neither has to trust.

mod tunnel_app;
mod tunnel_identity;
mod tunnel_secure;
mod tunnel_socket;

pub use tunnel_app::{App, Link};
pub use tunnel_identity::{Identity, PublicKey};
pub use tunnel_secure::{Secured, accept, connect};
pub use tunnel_socket::{Bytes, Socket, bytes, dial};
