//! The profile that agents get if the user chooses nothing. Enough for common work, without the user's own files.

use huxflux_kernel::Result;

use crate::profiles_model::ProfileContent;

pub(crate) const NAME: &str = "Standard";

/// It opens compilers with their libraries, and the places that code and packages come from. An agent could also
/// send something to most of those hosts. Folders that can hold passwords, such as `~/.cargo`, are never in it.
pub(crate) fn standard() -> Result<ProfileContent> {
    Ok(serde_json::from_str(include_str!("standard.json"))?)
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::Network;

    use super::*;

    #[test]
    fn it_is_valid_and_opens_nothing_private() {
        let standard = standard().unwrap().checked().unwrap();
        assert_eq!((standard.name.as_str(), standard.change.len()), (NAME, 0));
        for folder in ["~/.cargo", "~/.ssh", "~/.aws", "~/.config", "~/.npmrc", "~/.local/share"] {
            assert!(!standard.read.iter().any(|open| open == folder), "{folder}");
        }
        let Network::Hosts(hosts) = standard.network else { panic!("it opens everything") };
        assert!(!hosts.iter().any(|host| host.is_pattern() || host.is_local()));
    }
}
