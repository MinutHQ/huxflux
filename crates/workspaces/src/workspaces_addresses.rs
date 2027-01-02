//! Compares addresses of repositories.

/// Whether both lead to the same repository, such as one over HTTPS and one over SSH.
pub(crate) fn same_address(one: &str, other: &str) -> bool {
    place_of(one).is_some_and(|place| place_of(other) == Some(place))
}

/// The host and the path.
fn place_of(url: &str) -> Option<(String, &str)> {
    let (host, path) = match url.trim().split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.trim().split_once(':')?,
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let path = path.trim_matches('/');
    Some((host.to_lowercase(), path.strip_suffix(".git").unwrap_or(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_repository_can_have_several_addresses() {
        let same =
            ["https://Example.com/me/app.git", "git@example.com:me/app", "ssh://git@example.com/me/app/"];
        for one in same {
            assert!(same.iter().all(|other| same_address(one, other)), "{one}");
            assert!(!same_address(one, "https://example.com/me/apps"), "{one}");
            assert!(!same_address(one, "https://example.org/me/app"), "{one}");
        }
        assert!(!same_address("app", "app"), "not an address");
    }
}
