use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A login that the harness keeps in the Keychain of a Mac, and reaches by starting `security`. With limits, it gets
/// these entries and no others. Huxflux accepts this only from this machine, never from a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keychain {
    /// Their exact names. `{folder}` stands for what the harness adds if its login has a folder of its own: `-` and
    /// the first 8 digits of that path's SHA-256.
    pub entries: Vec<String>,
    /// The environment variable that holds this folder.
    pub folder: String,
}

const FOLDER: &str = "{folder}";

impl Keychain {
    /// Each name that the harness asks for with `asked` as its folder, and the entry that the user's login has, which
    /// was made with `real`.
    pub fn names(&self, asked: Option<&str>, real: Option<&str>) -> BTreeMap<String, String> {
        let (asked, real) = (added(asked), added(real));
        let names = self.entries.iter();
        names.map(|name| (name.replace(FOLDER, &asked), name.replace(FOLDER, &real))).collect()
    }

    /// What is wrong with it, because these become commands.
    pub(crate) fn problem(&self) -> Option<String> {
        let is_plain = |name: &String| {
            let fixed = name.replace(FOLDER, "");
            !fixed.trim().is_empty() && fixed.chars().all(|c| c.is_ascii_alphanumeric() || " -_.".contains(c))
        };
        let wrong = self.entries.iter().find(|name| !is_plain(name))?;
        Some(format!("\"{wrong}\" can't be the name of an entry in the Keychain."))
    }
}

fn added(folder: Option<&str>) -> String {
    let Some(folder) = folder else { return String::new() };
    let digest = Sha256::digest(folder);
    digest.iter().take(4).fold("-".to_owned(), |text, byte| format!("{text}{byte:02x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Harnesses;

    fn keychain(entries: &[&str]) -> Keychain {
        Keychain { entries: entries.iter().map(ToString::to_string).collect(), folder: "AT".into() }
    }

    #[test]
    fn a_folder_changes_what_is_asked_for_and_not_what_is_meant() {
        // `printf %s /home/me/.claude | sha256sum`
        let folder = "/home/me/.claude";
        let digits = "cb67f5c9";
        let keychain = keychain(&["Login{folder}", "Login{folder}-more"]);
        let own = keychain.names(Some(folder), None);
        let expected = [
            (format!("Login-{digits}"), "Login".to_owned()),
            (format!("Login-{digits}-more"), "Login-more".to_owned()),
        ];
        assert_eq!(own, expected.into());
        let other = keychain.names(Some(folder), Some(folder));
        assert!(other.iter().all(|(asked, real)| asked == real && asked.contains(digits)));
    }

    #[test]
    fn names_that_could_be_more_than_a_name_are_refused() {
        for bad in ["", "{folder}", "a\" -s \"b", "a\nb", "a\\", "é"] {
            assert!(keychain(&["fine", bad]).problem().is_some(), "{bad:?}");
        }
        for harness in Harnesses::built_in().unwrap().all() {
            assert_eq!(harness.keychain.as_ref().and_then(Keychain::problem), None);
        }
    }
}
