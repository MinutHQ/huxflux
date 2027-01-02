//! Ways to reach the user's devices. All follow open standards.

mod email;
mod push_encryption;
mod push_sender;
mod push_vapid;
mod web_push;
mod webhook;

pub use email::Email;
pub use push_vapid::HubKey;
pub use web_push::WebPush;
pub use webhook::Webhook;
