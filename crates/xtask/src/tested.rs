//! Business logic must have tests: unit tests for rules, an integration test for each command.

use std::{fs, path::Path};

use crate::layers::FEATURES;

pub(crate) fn check(root: &Path) -> anyhow::Result<Vec<String>> {
    let mut problems = Vec::new();
    for feature in FEATURES {
        let folder = root.join("crates").join(feature);
        let model = folder.join(format!("src/{feature}_model.rs"));
        if model.is_file() && !has_test(&fs::read_to_string(&model)?) {
            problems.push(format!("crates/{feature}/src/{feature}_model.rs: rules need unit tests"));
        }
        let commands = folder.join("src/commands");
        if !commands.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&commands)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let test = folder.join("tests").join(&name);
            if !test.is_file() || !has_test(&fs::read_to_string(&test)?) {
                problems.push(format!("crates/{feature}/src/commands/{name}: needs a test in tests/{name}"));
            }
        }
    }
    Ok(problems)
}

fn has_test(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| line == "#[test]" || line.starts_with("#[tokio::test"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untested_rules_and_commands_are_reported() {
        let root = tempfile::tempdir().unwrap();
        let tasks = root.path().join("crates/tasks");
        fs::create_dir_all(tasks.join("src/commands")).unwrap();
        fs::create_dir_all(tasks.join("tests")).unwrap();
        fs::write(tasks.join("src/tasks_model.rs"), "fn rule() {}").unwrap();
        fs::write(tasks.join("src/commands/assign.rs"), "").unwrap();
        assert_eq!(check(root.path()).unwrap().len(), 2);

        fs::write(tasks.join("src/tasks_model.rs"), "#[test]\nfn rule_holds() {}").unwrap();
        fs::write(tasks.join("tests/assign.rs"), "// later").unwrap();
        assert_eq!(check(root.path()).unwrap().len(), 1, "an empty test file does not count");

        fs::write(tasks.join("tests/assign.rs"), "#[tokio::test]\nasync fn assigns() {}").unwrap();
        assert_eq!(check(root.path()).unwrap().len(), 0);
    }
}
