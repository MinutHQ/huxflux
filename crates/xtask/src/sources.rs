//! Rules about files: their size, their names, where SQL may live and what must not be global.

use std::{fs, path::Path};

use crate::layers::FEATURES;

const MAX_LINES: usize = 400;
const MAX_COMMENT_LINES: usize = 3;
const VAGUE_NAMES: &[&str] = &["utils", "util", "helpers", "common", "misc", "types", "shutdown", "manager"];
/// The rest asks what a system can do, not which one it is.
const PRODUCTS: &[&str] =
    &["git", "github", "gitlab", "jujutsu", "jev", "kev", "linear", "jira", "vercel", "modal"];
const MAY_NAME_PRODUCTS: &[&str] = &[
    // The address where its own versions are.
    "crates/cli/src/cli_own_releases.rs",
    // Tells the user what is installed.
    "crates/cli/src/cli_found.rs",
    // Makes repositories for agents to work in.
    "crates/example/src/example_repositories.rs",
    "crates/git/",
    "crates/github/",
    "crates/hub/src/hub_code_hosts.rs",
    "crates/hub/src/hub_deciders.rs",
    // The earlier version knew nothing else.
    "crates/importer/",
    "crates/jev/",
    // Apps choose an icon by it.
    "crates/kernel/src/link.rs",
    // Addresses of repositories can end in the name of a system.
    "crates/placement/src/placement_facts.rs",
    "crates/runner/src/runner_systems.rs",
    "crates/workspaces/src/workspaces_addresses.rs",
];
const SQL_CALLS: &[&str] = &[".execute(", ".prepare(", ".prepare_cached(", ".query_row(", ".execute_batch("];
const GLOBAL_STATE: &[&str] = &["static mut ", "LazyLock<", "OnceLock<", "OnceCell<", "thread_local!"];

pub(crate) fn check(root: &Path) -> anyhow::Result<Vec<String>> {
    let mut problems = Vec::new();
    visit(&root.join("crates"), &mut |path| {
        let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        problems.extend(check_file(&shown, &fs::read_to_string(path)?));
        Ok(())
    })?;
    Ok(problems)
}

pub(crate) fn visit(
    directory: &Path,
    file: &mut impl FnMut(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            visit(&path, file)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            file(&path)?;
        }
    }
    Ok(())
}

fn check_file(path: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let name = Path::new(path).file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    let lines = text.lines().count();
    if lines > MAX_LINES {
        problems.push(format!("{path}: {lines} lines, the maximum is {MAX_LINES}. Split it"));
    }
    let feature = feature_file(path);
    let own_name =
        feature.and_then(|(feature, _)| name.strip_prefix(feature)?.strip_prefix('_')).unwrap_or(name);
    if VAGUE_NAMES.contains(&own_name) {
        problems.push(format!("{path}: name the file after what it owns, not `{name}`"));
    }
    problems.extend(check_comments(path, text));
    if path.starts_with("crates/xtask/") || path.contains("/tests/") {
        return problems;
    }
    if let Some((feature, file)) = feature
        && !is_well_placed(feature, file)
    {
        problems
            .push(format!("{path}: expected lib.rs, {feature}_<what it does>.rs or commands/<action>.rs"));
    }
    let production = text.split("#[cfg(test)]").next().unwrap_or_default();
    if !MAY_NAME_PRODUCTS.iter().any(|allowed| path.starts_with(allowed)) {
        for (index, line) in production.lines().enumerate() {
            if let Some(product) = words(line).into_iter().find(|word| PRODUCTS.contains(&word.as_str())) {
                let at = index + 1;
                problems.push(format!(
                    "{path}:{at}: `{product}` belongs in its adapter. Use the standard's word"
                ));
            }
        }
    }
    for (index, line) in production.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let at = index + 1;
        if feature.is_some() && !is_store(own_name) && SQL_CALLS.iter().any(|call| line.contains(call)) {
            problems
                .push(format!("{path}:{at}: SQL belongs in <feature>_store.rs or <feature>_<part>_store.rs"));
        }
        if let Some((feature, _)) = feature {
            let code = line.trim_start();
            if code.starts_with("pub mod ") {
                problems.push(format!("{path}:{at}: keep modules private and list what is public in lib.rs"));
            }
            if code.starts_with("pub use huxflux_") {
                problems.push(format!("{path}:{at}: don't pass on another crate's items"));
            }
            let source = code.strip_prefix("pub use ").and_then(|rest| rest.split("::").next());
            if source.is_some_and(|module| module.starts_with(feature) && is_store(module)) {
                problems.push(format!("{path}:{at}: a feature's store is never public"));
            }
        }
        if GLOBAL_STATE.iter().any(|global| line.contains(global)) {
            problems.push(format!("{path}:{at}: no global state. Let a service own it and pass it in"));
        }
    }
    problems
}

fn is_store(name: &str) -> bool {
    name == "store" || name.ends_with("_store")
}

/// Also the parts of names, so `GitHub` and `use_git` contain `git`, but `digit` doesn't.
fn words(line: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_small = false;
    for c in line.chars() {
        let starts_word = c.is_ascii_uppercase() && was_small;
        if starts_word || !c.is_ascii_alphabetic() {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_ascii_alphabetic()) {
            word.push(c.to_ascii_lowercase());
        }
        was_small = c.is_ascii_lowercase();
    }
    words
}

fn check_comments(path: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut length = 0;
    for (index, line) in text.lines().enumerate() {
        let at = index + 1;
        let Some(comment) = line.trim_start().strip_prefix("//") else {
            length = 0;
            continue;
        };
        length += 1;
        let words = comment.trim_start_matches(['/', '!']).trim();
        if length == MAX_COMMENT_LINES + 1 {
            problems.push(format!("{path}:{at}: over {MAX_COMMENT_LINES} comment lines. Say why, briefly"));
        }
        if words.len() > 2 && words.chars().all(|c| "-=*#─".contains(c)) {
            problems.push(format!("{path}:{at}: no divider comments. Split the file instead"));
        }
        if !comment.starts_with(['/', '!']) && words.ends_with([';', '{', '}']) {
            problems.push(format!("{path}:{at}: delete code instead of commenting it out"));
        }
    }
    problems
}

/// Splits `crates/tasks/src/commands/create.rs` into `tasks` and `commands/create.rs`.
fn feature_file(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("crates/")?.split_once("/src/").filter(|(name, _)| FEATURES.contains(name))
}

fn is_well_placed(feature: &str, file: &str) -> bool {
    match file.split_once('/') {
        None => file == "lib.rs" || file.strip_prefix(feature).is_some_and(|rest| rest.starts_with('_')),
        Some((folder, action)) => folder == "commands" && !action.contains('/'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [String; 0] = [];

    #[test]
    fn sql_stays_in_the_store() {
        let sql = "fn f() { tx.execute(\"DELETE FROM agents\", []); }";
        assert_eq!(check_file("crates/agents/src/commands/stop.rs", sql).len(), 1);
        assert_eq!(check_file("crates/agents/src/agents_store.rs", sql), NONE);
        assert_eq!(check_file("crates/agents/src/agents_files_store.rs", sql), NONE);
        assert_eq!(check_file("crates/agents/tests/stop.rs", sql), NONE);
    }

    #[test]
    fn feature_files_carry_the_feature_name() {
        let problems = |file: &str| check_file(&format!("crates/tasks/src/{file}"), "").len();
        for file in ["lib.rs", "tasks_store.rs", "commands/create.rs"] {
            assert_eq!(problems(file), 0, "{file}");
        }
        for file in ["store.rs", "agents_store.rs", "api/http.rs", "commands/a/b.rs", "tasks_utils.rs"] {
            assert_eq!(problems(file), 1, "{file}");
        }
    }

    #[test]
    fn features_have_one_front_door() {
        let problems = |line: &str| check_file("crates/tasks/src/lib.rs", line).len();
        assert_eq!(problems("mod tasks_store;\npub use tasks_model::Task;"), 0);
        assert_eq!(problems("pub mod tasks_model;"), 1);
        assert_eq!(problems("pub use huxflux_agents::Agent;"), 1);
        assert_eq!(problems("pub use tasks_store::insert;"), 1);
        assert_eq!(problems("pub use tasks_files_store::insert;"), 1);
    }

    #[test]
    fn rejects_global_state_vague_names_and_long_files() {
        assert_eq!(check_file("crates/hub/src/app.rs", "static X: OnceLock<u8> = OnceLock::new();").len(), 1);
        assert_eq!(check_file("crates/hub/src/shutdown.rs", "").len(), 1);
        assert_eq!(check_file("crates/hub/src/app.rs", &"\n".repeat(401)).len(), 1);
    }

    #[test]
    fn comments_are_short_and_hold_no_code() {
        let problems = |text: &str| check_file("crates/hub/src/app.rs", text).len();
        assert_eq!(problems("// one\n// two\n// three\nfn f() {}\n// four"), 0);
        assert_eq!(problems("/// one\n/// two\n/// three\n/// four\n/// five"), 1);
        assert_eq!(problems("// --------"), 1);
        assert_eq!(problems("// start(agent);"), 1);
    }

    #[test]
    fn products_are_named_only_by_their_adapter() {
        let problems = |path: &str, line: &str| check_file(path, line).len();
        for line in
            ["use huxflux_git::Git;", "fn use_git() {}", "struct GitHubClient;", "// In Git, a branch"]
        {
            assert_eq!(problems("crates/runner/src/runner_agent.rs", line), 1, "{line}");
            assert_eq!(problems("crates/git/src/git_line.rs", line), 0, "{line}");
            assert_eq!(problems("crates/runner/tests/turns.rs", line), 0, "{line}");
        }
        for line in ["let digits = legitimate;", "fn is_digit() {}", "// A legitimate one"] {
            assert_eq!(problems("crates/runner/src/runner_agent.rs", line), 0, "{line}");
        }
    }

    #[test]
    fn test_modules_and_comments_are_exempt() {
        let text = "// OnceLock<u8> is not allowed\n#[cfg(test)]\nmod tests { static X: OnceLock<u8>; }";
        assert_eq!(check_file("crates/hub/src/app.rs", text), NONE);
    }
}
