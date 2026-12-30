//! Business logic must have tests: unit tests for rules, an integration test for each command.
//! Each crate has one test program that runs all its test files.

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
    for entry in fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        problems.extend(one_program(&entry.file_name().to_string_lossy(), &entry.path().join("tests"))?);
    }
    problems.sort();
    Ok(problems)
}

/// A file that `main.rs` forgets would never run, without any warning.
fn one_program(name: &str, tests: &Path) -> anyhow::Result<Vec<String>> {
    if !tests.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(tests)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            files.extend(path.file_stem().map(|stem| stem.to_string_lossy().into_owned()));
        }
    }
    let main = tests.join("main.rs");
    if !main.is_file() {
        let several = format!("crates/{name}/tests: several test files need a main.rs that lists them");
        return Ok((files.len() > 1).then_some(several).into_iter().collect());
    }
    let listed = fs::read_to_string(main)?;
    files.retain(|file| file != "main" && !listed.lines().any(|line| line == format!("mod {file};")));
    Ok(files.iter().map(|file| format!("crates/{name}/tests/{file}.rs: isn't listed in main.rs")).collect())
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

    #[test]
    fn test_files_that_would_not_run_are_reported() {
        let root = tempfile::tempdir().unwrap();
        let tests = root.path().join("crates/git/tests");
        fs::create_dir_all(&tests).unwrap();
        fs::write(tests.join("one.rs"), "").unwrap();
        assert_eq!(check(root.path()).unwrap().len(), 0, "a single file is a program of its own");

        fs::write(tests.join("two.rs"), "").unwrap();
        assert_eq!(check(root.path()).unwrap().len(), 1);

        fs::write(tests.join("main.rs"), "mod one;\n// mod two;\n").unwrap();
        let problems = check(root.path()).unwrap();
        assert_eq!(problems, ["crates/git/tests/two.rs: isn't listed in main.rs"]);
    }
}
