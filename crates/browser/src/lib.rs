//! Reaches a hub through a relay from a web page. The page brings the WebSocket, and everything else is here.
//!
//! `browser_page` is what JavaScript sees. The rest also runs outside a browser, for tests.

mod browser_client;
mod browser_page;
mod browser_wire;

pub use browser_client::{Answer, Client, Upload};
pub use browser_page::{Connection, PageAnswer, PairingLink, new_key, read_link};
pub use browser_wire::Wire;
