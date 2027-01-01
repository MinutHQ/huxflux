//! What the text itself and earlier choices say. Pure.

use huxflux_kernel::RepositoryId;
use huxflux_tasks::Confirmed;
use huxflux_workspaces::Repository;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// Can't mean another repository.
    Certain(RepositoryId, String),
    /// A word can mean something else, and tickets of one kind can belong in several repositories.
    Probable(RepositoryId, String),
    /// Several fit, or none. Those that were mentioned.
    Unknown(Vec<RepositoryId>),
}

pub(crate) fn fact(text: &str, candidates: &[Repository], confirmed: &[Confirmed]) -> Fact {
    let text = text.to_lowercase();
    let by_address: Vec<_> = candidates.iter().filter(|known| has_address(&text, known)).collect();
    if let [one] = by_address.as_slice() {
        return Fact::Certain(one.id, "The task has its address.".into());
    }
    if !by_address.is_empty() {
        return Fact::Unknown(ids(&by_address));
    }
    let by_name: Vec<_> =
        candidates.iter().filter(|known| has_word(&text, &known.name.to_lowercase())).collect();
    let learned = learned(&text, candidates, confirmed);
    match (by_name.as_slice(), learned) {
        ([one], learned) if learned.as_ref().is_none_or(|(id, _)| *id == one.id) => {
            Fact::Probable(one.id, format!("The task mentions \"{}\".", one.name))
        }
        ([], Some((id, kind))) => {
            Fact::Probable(id, format!("You chose it for the other {} tasks.", kind.to_uppercase()))
        }
        (mentioned, learned) => {
            let mut all = ids(mentioned);
            all.extend(learned.map(|(id, _)| id));
            Fact::Unknown(all)
        }
    }
}

fn ids(repositories: &[&Repository]) -> Vec<RepositoryId> {
    repositories.iter().map(|repository| repository.id).collect()
}

/// `github.com/acme/web`, however the address is written.
pub(crate) fn path_of(url: &str) -> String {
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split_once('@').map_or(url, |(_, rest)| rest).trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url).replace(':', "/").to_lowercase()
}

fn has_address(text: &str, repository: &Repository) -> bool {
    let Some(path) = repository.url.as_deref().map(path_of) else { return false };
    let short = path.split_once('/').map(|(_, short)| short).filter(|short| short.contains('/'));
    // In front of a short one, a slash means that it is part of something else.
    has(&text.replace(':', "/"), &path, |before| before == '/' || !is_part(before))
        || short.is_some_and(|short| has(text, short, |before| before != '/' && !is_part(before)))
}

fn has_word(text: &str, word: &str) -> bool {
    // With a slash, it is a folder.
    has(text, word, |before| before != '/' && !is_part(before)) && !text.contains(&format!("{word}/"))
}

const fn is_part(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_' | '.') || !letter.is_ascii()
}

/// Whether the text has this, and not only as a part of something longer.
fn has(text: &str, wanted: &str, may_be_before: impl Fn(char) -> bool) -> bool {
    text.match_indices(wanted).any(|(start, _)| {
        let before = text.get(..start).and_then(|before| before.chars().next_back());
        let after = text.get(start + wanted.len()..).unwrap_or_default();
        let after = after.strip_prefix(".git").unwrap_or(after);
        // A dot can end the sentence.
        let after = after.strip_prefix('.').filter(|rest| !rest.starts_with(is_part)).unwrap_or(after);
        before.is_none_or(&may_be_before) && !after.starts_with(is_part)
    })
}

/// `web` of `WEB-123`, which says which project of the ticket system it is from.
fn ticket_kinds(text: &str) -> impl Iterator<Item = String> {
    text.split(|letter: char| !letter.is_alphanumeric() && letter != '-').filter_map(|word| {
        let (kind, number) = word.split_once('-')?;
        let is_kind = kind.len() >= 2
            && kind.chars().all(|letter| letter.is_ascii_alphanumeric())
            && kind.starts_with(|letter: char| letter.is_ascii_alphabetic());
        let is_number = !number.is_empty() && number.chars().all(|letter| letter.is_ascii_digit());
        (is_kind && is_number).then(|| kind.to_lowercase())
    })
}

/// Only if the user always chose the same one.
fn learned(text: &str, candidates: &[Repository], confirmed: &[Confirmed]) -> Option<(RepositoryId, String)> {
    let mut found = ticket_kinds(text).filter_map(|kind| {
        let same_kind = |earlier: &&Confirmed| {
            let link = earlier.link.as_deref().unwrap_or_default();
            let words = [link, &earlier.title, &earlier.text];
            words.into_iter().flat_map(ticket_kinds).any(|other| other == kind)
        };
        let mut chosen = confirmed.iter().filter(same_kind).map(|earlier| earlier.repository);
        let first = chosen.next().filter(|first| candidates.iter().any(|known| known.id == *first))?;
        chosen.all(|other| other == first).then_some((first, kind))
    });
    let first = found.next()?;
    found.all(|(id, _)| id == first.0).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(name: &str, url: &str) -> Repository {
        Repository {
            id: RepositoryId::generate(),
            name: name.into(),
            url: Some(url.into()),
            base: None,
            folders: Vec::new(),
        }
    }

    fn all() -> Vec<Repository> {
        vec![
            repository("web", "https://github.com/acme/web.git"),
            repository("api", "git@github.com:acme/api.git"),
            repository("web-tools", "ssh://git@git.example.com/tools/web-tools"),
        ]
    }

    /// `web!` if it is certain, `web?` if it is probable, or the mentioned ones.
    fn found(text: &str, confirmed: &[(&str, usize)]) -> String {
        let all = all();
        let name = |id| all.iter().find(|known| known.id == id).unwrap().name.clone();
        let confirmed: Vec<_> = confirmed
            .iter()
            .map(|(title, index)| Confirmed {
                title: (*title).into(),
                text: String::new(),
                link: None,
                repository: all[*index].id,
            })
            .collect();
        match fact(text, &all, &confirmed) {
            Fact::Certain(id, _) => name(id) + "!",
            Fact::Probable(id, _) => name(id) + "?",
            Fact::Unknown(ids) => ids.into_iter().map(name).collect::<Vec<_>>().join(" "),
        }
    }

    #[test]
    fn an_address_is_certain() {
        for (text, expected) in [
            ("See https://github.com/acme/web/issues/5", "web!"),
            ("See https://github.com/Acme/Web.", "web!"),
            ("clone git@github.com:acme/api.git and look", "api!"),
            ("clone https://github.com/acme/web.git", "web!"),
            ("in acme/api, fix it", "api!"),
            ("ssh://git@git.example.com/tools/web-tools", "web-tools!"),
            ("like acme/web but in acme/api", "web api"),
            // Another host, a longer name and a folder.
            ("https://gitlab.com/acme/web", ""),
            ("https://github.com/acme/web-old", ""),
            ("https://github.com/acme/web.old", ""),
            ("notgithub.com/acme/web", ""),
            ("open src/acme/web", ""),
        ] {
            assert_eq!(found(text, &[]), expected, "{text}");
        }
    }

    #[test]
    fn a_name_is_only_probable() {
        for (text, expected) in [
            ("Fix the login in web", "web?"),
            ("Fix the API.", "api?"),
            ("`web-tools` is slow", "web-tools?"),
            ("web and api disagree", "web api"),
            ("the website and the webhook", ""),
            ("see api/routes.rs", ""),
            ("rapid åweb", ""),
        ] {
            assert_eq!(found(text, &[]), expected, "{text}");
        }
    }

    #[test]
    fn earlier_choices_count_if_they_all_agree() {
        let same = &[("SHOP-1 Cart", 1), ("Later: SHOP-2", 1), ("OPS-9", 0)];
        assert_eq!(found("SHOP-77 Slow checkout", same), "api?");
        assert_eq!(found("https://tickets.example.com/browse/shop-77", same), "api?");
        assert_eq!(found("SHOP-77", &[("SHOP-1", 1), ("SHOP-2", 0)]), "");
        assert_eq!(found("SHOP-77 and OPS-1", same), "");
        assert_eq!(found("SHOP-77 in web", same), "web api", "they disagree");
        assert_eq!(found("SHOP-77 in api", same), "api?");
        assert_eq!(found("WORKSHOP-77, 2024-10, x-1, SHOP-1a", same), "");
    }
}
