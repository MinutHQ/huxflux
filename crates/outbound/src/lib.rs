//! How the hub reaches servers that its user has named: only on the internet, without being sent elsewhere, and signed
//! in with OAuth.

mod outbound_answer;
mod outbound_credentials;
mod outbound_network;
mod outbound_oauth;
mod outbound_renewals;
mod outbound_trouble;

pub use outbound_answer::{LONGEST, answer, judged, limited, read};
pub use outbound_credentials::{Credentials, Renewal};
pub use outbound_network::Network;
pub use outbound_oauth::{App, Returned, SignIns, Started, finish, returned, revoke, start};
pub use outbound_renewals::{Kept, Renewals};
pub use outbound_trouble::{Outcome, Trouble};
