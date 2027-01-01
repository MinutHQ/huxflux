use std::{
    collections::BTreeMap,
    path::{Component, Path},
};

use serde::{Deserialize, Serialize};

use crate::harness_definition::Needs;

/// How conversations stay apart on a system that can't show another folder in place of the real one, such as a Mac.
/// The harness has to support this itself, and go on using the login that the user has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apart {
    /// Makes it keep conversations elsewhere. `{own}` is a folder of its workspace, and `{user}` the user's home.
    pub environment: BTreeMap<String, String>,
    /// Its folders that `environment` moves into `{own}`, under the same name. Settings in them become links there.
    #[serde(default)]
    pub moved: Vec<String>,
    /// More folders in its home that hold conversations. They lead into `{own}`.
    #[serde(default)]
    pub kept: Vec<String>,
    /// What it still changes in the real place of a moved folder, for its login. A `*` at the end stands for any text.
    #[serde(default)]
    pub login: Vec<String>,
    /// Other files that can hold parts of conversations. They are closed, like everything in `private`.
    #[serde(default)]
    pub closed: Vec<String>,
}

impl Apart {
    /// What to set for a program, with the real paths.
    pub fn environment(&self, own: &Path, user: &Path) -> BTreeMap<String, String> {
        let filled = |value: &String| {
            value.replace("{own}", &own.to_string_lossy()).replace("{user}", &user.to_string_lossy())
        };
        self.environment.iter().map(|(name, value)| (name.clone(), filled(value))).collect()
    }

    /// What is wrong with it, because these become paths and rules.
    pub(crate) fn problem(&self, needs: &Needs) -> Option<String> {
        let paths = [&self.moved, &self.kept, &self.login, &self.closed];
        if let Some(path) = paths.into_iter().flatten().find(|path| !is_plain(path)) {
            return Some(format!("\"{path}\" has to be a path in the user's home."));
        }
        let missing = self.moved.iter().find(|folder| !needs.folders.contains_key(*folder))?;
        Some(format!("\"{missing}\" is moved, but isn't one of its folders."))
    }
}

pub(crate) fn is_plain(path: &str) -> bool {
    let mut parts = Path::new(path).components().peekable();
    parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use crate::{Harnesses, Needs};

    use super::*;

    #[test]
    fn the_paths_are_filled_in() {
        let environment = [("A", "{own}/x"), ("B", "{user}/.y"), ("C", "plain")];
        let environment = environment.map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        let apart = Apart { environment, ..Apart::default() };
        let filled = apart.environment(Path::new("/own"), Path::new("/home/me"));
        assert_eq!(filled.into_values().collect::<Vec<_>>(), ["/own/x", "/home/me/.y", "plain"]);
    }

    #[test]
    fn only_paths_in_the_home_are_accepted() {
        let needs =
            Needs { folders: [(".a".to_owned(), crate::OwnFolder::default())].into(), ..Needs::default() };
        let moved = |folder: &str| Apart { moved: vec![folder.into()], ..Apart::default() }.problem(&needs);
        assert_eq!(moved(".a"), None);
        assert!(moved(".b").unwrap().contains("isn't one of its folders"));
        for path in ["../x", "/etc", "a/../b", ""] {
            for apart in [
                Apart { kept: vec![path.into()], ..Apart::default() },
                Apart { login: vec![path.into()], ..Apart::default() },
                Apart { closed: vec![path.into()], ..Apart::default() },
            ] {
                assert!(apart.problem(&needs).is_some(), "{path}");
            }
        }
    }

    #[test]
    fn a_login_of_the_built_in_ones_never_moves() {
        let harnesses = Harnesses::built_in().unwrap();
        let apart = |name: &str| harnesses.named(name).unwrap().needs.clone().and_then(|needs| needs.apart);
        // Its login is in the folder that would have to move.
        assert_eq!(apart("codex"), None);
        for name in ["claude", "gemini", "pi"] {
            let Apart { environment, moved, login, .. } = apart(name).unwrap();
            assert!(!environment.is_empty(), "{name}");
            let stays = environment.values().any(|value| value.starts_with("{user}/"));
            assert!(moved.is_empty() || (stays && !login.is_empty()), "{name}");
        }
    }
}
