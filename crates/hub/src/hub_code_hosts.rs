//! The only place outside an adapter that names a code host.

use std::sync::Arc;

use huxflux_github::{Github, Program};
use huxflux_pulls::CodeHosts;
use huxflux_store::Clock;

/// Those that come with Huxflux. They use the sign-in of the computer that the hub runs on.
pub fn built_in_code_hosts() -> CodeHosts {
    let domain = "github.com";
    CodeHosts::new(vec![Arc::new(Github::new(domain, Arc::new(Program::new(domain)), Clock::default()))])
}
