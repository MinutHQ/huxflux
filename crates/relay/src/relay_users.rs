use std::{collections::BTreeSet, str::FromStr};

use anyhow::ensure;

use crate::relay_store::Person;

/// Who may sign in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Users {
    /// Everyone whom the identity provider knows.
    Any,
    /// Email addresses, and domains such as `example.com`.
    Only(BTreeSet<String>),
}

impl Users {
    pub(crate) fn allow(&self, person: &Person) -> bool {
        let Self::Only(allowed) = self else { return true };
        let Some((_, domain)) = person.email.split_once('@') else { return false };
        allowed.contains(&person.email) || (person.vouched && allowed.contains(domain))
    }
}

impl FromStr for Users {
    type Err = anyhow::Error;

    /// `any`, or addresses and domains with commas between them.
    fn from_str(text: &str) -> anyhow::Result<Self> {
        if text.trim() == "any" {
            return Ok(Self::Any);
        }
        let allowed: BTreeSet<String> = text.split(',').map(|entry| entry.trim().to_lowercase()).collect();
        for entry in &allowed {
            let domain = match entry.split_once('@') {
                Some((name, domain)) if !name.is_empty() => domain,
                Some(_) => "",
                None => entry,
            };
            let is_domain = domain.split('.').count() > 1
                && domain.split('.').all(|part| {
                    !part.is_empty() && part.chars().all(|letter| letter.is_alphanumeric() || letter == '-')
                });
            ensure!(is_domain, "`{entry}` is neither an email address nor a domain such as `example.com`");
        }
        Ok(Self::Only(allowed))
    }
}

/// In one spelling. `None` if it isn't clear which domain it belongs to.
pub(crate) fn clean_email(email: &str) -> Option<String> {
    let (name, domain) = email.split_once('@')?;
    let clear = |part: &str| {
        !part.is_empty()
            && !part.contains(|letter: char| {
                letter == '@'
                    || letter == ','
                    || letter == '"'
                    || letter.is_whitespace()
                    || letter.is_control()
            })
    };
    (clear(name) && clear(domain) && email.len() <= 320).then(|| email.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(users: &str, email: &str, vouched: bool) -> bool {
        let Some(email) = clean_email(email) else { return false };
        users.parse::<Users>().unwrap().allow(&Person { owner: "1".into(), email, vouched })
    }

    #[test]
    fn a_domain_allows_only_itself() {
        let users = "example.com, guest@other.example";
        for (email, expected) in [
            ("alice@example.com", true),
            ("Alice@Example.COM", true),
            ("guest@other.example", true),
            ("alice@other.example", false),
            ("alice@notexample.com", false),
            ("alice@sub.example.com", false),
            ("alice@example.com.evil.example", false),
            ("alice@example.com@evil.example", false),
            ("alice@evil.example@example.com", false),
            ("\"a@example.com\"@evil.example", false),
            ("alice@example.com ", false),
            ("alice@example.com\0", false),
            ("alice@ехample.com", false),
            ("example.com", false),
            ("@example.com", false),
            ("", false),
        ] {
            assert_eq!(allows(users, email, true), expected, "{email}");
        }
        assert!(!allows(users, "alice@example.com", false), "the provider doesn't answer for the domain");
        assert!(allows(users, "guest@other.example", false), "this address was named itself");
        assert!(allows("any", "alice@evil.example", false));
    }

    #[test]
    fn a_wrong_list_is_refused_and_allows_nobody_by_accident() {
        for wrong in ["", ",", "example.com,", "example", "@example.com", "*.example.com", "*", "a b.com"] {
            assert!(wrong.parse::<Users>().is_err(), "{wrong}");
        }
    }
}
