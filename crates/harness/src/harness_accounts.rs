use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use crate::harness_apart::is_plain;

/// How a harness keeps a second login apart from the one that the user has. Huxflux makes two folders for each
/// account: `{home}` with conversations and links to the user's settings, and `{login}` with nothing but the login.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accounts {
    /// Makes it use these folders. Each has the same folders in it as the user's home.
    pub environment: BTreeMap<String, String>,
    /// Login files that it looks for in `{home}`. They become links into `{login}`, so it has to save through a link.
    #[serde(default)]
    pub login: Vec<String>,
    /// Settings that can hold a login, so an account doesn't get those of the user.
    #[serde(default)]
    pub not_shared: Vec<String>,
    /// The harness's own command that signs out without asking anything. Without it, the user signs out in a terminal.
    #[serde(default)]
    pub sign_out: Option<String>,
}

impl Accounts {
    /// What to set for a program, with the real folders.
    pub fn environment(&self, home: &Path, login: &Path) -> BTreeMap<String, String> {
        let filled = |value: &String| {
            value.replace("{home}", &home.to_string_lossy()).replace("{login}", &login.to_string_lossy())
        };
        self.environment.iter().map(|(name, value)| (name.clone(), filled(value))).collect()
    }

    /// What is wrong with it. Without a folder of its own, a new account would replace the login of the user.
    pub(crate) fn problem(&self) -> Option<String> {
        if let Some(path) = self.login.iter().chain(&self.not_shared).find(|path| !is_plain(path)) {
            return Some(format!("\"{path}\" has to be a path in the user's home."));
        }
        let moves = self.environment.values().any(|value| value.starts_with("{home}"));
        (!moves).then(|| "`accounts` has to move its folder to `{home}`.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Harnesses;

    #[test]
    fn a_login_can_not_end_up_at_the_users_own_place() {
        let accounts = |value: &str, login: &str| Accounts {
            environment: [("AT".to_owned(), value.to_owned())].into(),
            login: vec![login.into()],
            ..Accounts::default()
        };
        assert_eq!(accounts("{home}/.a", ".a/login").problem(), None);
        for (value, login) in [("/x", ".a"), ("{login}", ".a"), ("{home}", "../a"), ("{home}", "/a")] {
            assert!(accounts(value, login).problem().is_some(), "{value} {login}");
        }
        let filled = accounts("{home}/.a:{login}/.a", "a").environment(Path::new("/h"), Path::new("/l"));
        assert_eq!(filled["AT"], "/h/.a:/l/.a");
    }

    #[test]
    fn the_built_in_ones_say_where_their_login_goes() {
        let harnesses = Harnesses::built_in().unwrap();
        for harness in harnesses.all() {
            let Some(accounts) = &harness.accounts else {
                assert_eq!(harness.name, "antigravity", "nobody knows how it could have two");
                continue;
            };
            let apart = accounts.environment.values().any(|value| value.starts_with("{login}"));
            assert!(apart || !accounts.login.is_empty(), "{}", harness.name);
            let folders = &harness.needs.as_ref().unwrap().folders;
            for path in accounts.login.iter().chain(&accounts.not_shared) {
                assert!(folders.keys().any(|folder| path.starts_with(&format!("{folder}/"))), "{path}");
            }
        }
    }
}
