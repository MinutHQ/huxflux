use url::Url;

/// The repository at an address, in lower case, because GitHub ignores case.
pub(crate) fn repository(domain: &str, address: &str) -> Option<String> {
    let (host, path) = split(address)?;
    if !is_ours(domain, &host) {
        return None;
    }
    let path = path.trim_matches('/');
    name(path.strip_suffix(".git").unwrap_or(path))
}

pub(crate) fn pull(domain: &str, address: &str) -> Option<(String, u64)> {
    let url = Url::parse(address.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !is_ours(domain, url.host_str()?) {
        return None;
    }
    let mut parts = url.path_segments()?;
    let repository = name(&format!("{}/{}", parts.next()?, parts.next()?))?;
    let number = parts.next().filter(|word| *word == "pull").and_then(|_| parts.next())?;
    Some((repository, number.parse().ok()?))
}

/// The host and the path of an address in any of the forms that Git takes.
pub fn split(address: &str) -> Option<(String, String)> {
    let address = address.trim();
    if address.contains("://") {
        let url = Url::parse(address).ok()?;
        let is_known = matches!(url.scheme(), "http" | "https" | "ssh" | "git" | "git+ssh");
        return is_known.then_some((url.host_str()?.into(), url.path().into()));
    }
    // The short form for SSH, such as `git@example.com:me/app.git`.
    let (host, path) = address.split_once(':')?;
    let host = host.rsplit('@').next()?;
    Some((host.into(), path.into()))
}

/// `ssh.` is GitHub's address for networks that block the usual port.
fn is_ours(domain: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    [host.as_str(), host.trim_start_matches("www."), host.trim_start_matches("ssh.")].contains(&domain)
}

/// Becomes a part of the address of requests, so nothing else may get in.
fn name(path: &str) -> Option<String> {
    let (owner, name) = path.split_once('/')?;
    let is_fine = |part: &str| {
        let is_word = |one: char| one.is_ascii_alphanumeric() || matches!(one, '-' | '_' | '.');
        !part.is_empty() && part.chars().all(is_word) && !part.chars().all(|one| one == '.')
    };
    (is_fine(owner) && is_fine(name)).then(|| path.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_an_address_is_the_same_repository() {
        for address in [
            "https://github.com/Me/App",
            "https://github.com/me/app.git/",
            "https://name:secret@www.github.com/me/app.git",
            "ssh://git@github.com:22/me/app.git",
            "ssh://git@ssh.github.com:443/me/app.git",
            "git@github.com:me/app.git",
            "github.com:me/app",
        ] {
            assert_eq!(repository("github.com", address).as_deref(), Some("me/app"), "{address}");
        }
    }

    #[test]
    fn other_addresses_are_not_ours() {
        for address in [
            "https://gitlab.com/me/app",
            "https://github.com.example.com/me/app",
            "https://github.com/me",
            "https://github.com/me/app/more",
            "https://github.com/me/..",
            "https://github.com/me/a%3Fb",
            "git@github.com:me/{repo}",
            "/home/github.com/me/app",
            "file:///github.com/me/app",
            "",
        ] {
            assert_eq!(repository("github.com", address), None, "{address}");
        }
        let own = repository("git.example.com", "https://git.example.com/me/app");
        assert_eq!(own.as_deref(), Some("me/app"));
    }

    #[test]
    fn a_page_of_a_pull_request_is_recognised() {
        let found = Some(("me/app".to_owned(), 12));
        for address in
            ["https://github.com/Me/App/pull/12", "https://github.com/me/app/pull/12/files?w=1#diff"]
        {
            assert_eq!(pull("github.com", address), found, "{address}");
        }
        for address in
            ["https://github.com/me/app/issues/12", "https://github.com/me/app/pull/x", "me/app#12"]
        {
            assert_eq!(pull("github.com", address), None, "{address}");
        }
    }
}
