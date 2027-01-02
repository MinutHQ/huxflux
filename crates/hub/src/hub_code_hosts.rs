//! The only place outside an adapter that names a code host.

use std::sync::Arc;

use huxflux_github::{Github, Program, split_address};
use huxflux_pulls::CodeHosts;
use huxflux_store::Clock;

/// Those that come with Huxflux. They use the sign-in of the computer that the hub runs on.
pub fn built_in_code_hosts() -> CodeHosts {
    let domain = "github.com";
    CodeHosts::new(vec![Arc::new(Github::new(domain, Arc::new(Program::new(domain)), Clock::default()))])
}

/// The host and the repository that work was published to.
pub(crate) fn published_to(address: &str) -> Option<(String, String)> {
    let (host, path) = split_address(address)?;
    Some((host.to_ascii_lowercase(), repository_at(&path).into()))
}

/// The repository at the path of such an address.
pub(crate) fn repository_at(path: &str) -> &str {
    let path = path.trim_matches('/');
    path.strip_suffix(".git").unwrap_or(path)
}
