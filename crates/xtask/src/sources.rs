//! Rules about files: their size, their names, where SQL may live and what must not be global.

use std::{fs, path::Path};

const MAX_LINES: usize = 400;
const VAGUE_NAMES: &[&str] = &["utils", "util", "helpers", "common", "misc", "shutdown", "manager"];
const SQL_FILES: &[&str] = &["store", "queries"];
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

fn visit(directory: &Path, file: &mut impl FnMut(&Path) -> anyhow::Result<()>) -> anyhow::Result<()> {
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
    if VAGUE_NAMES.contains(&name) {
        problems.push(format!("{path}: name the file after what it owns, not `{name}`"));
    }
    if path.starts_with("crates/xtask/") || path.contains("/tests/") {
        return problems;
    }
    let production = text.split("#[cfg(test)]").next().unwrap_or_default();
    let feature = path.starts_with("crates/features/");
    for (index, line) in production.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let at = index + 1;
        if feature && !SQL_FILES.contains(&name) && SQL_CALLS.iter().any(|call| line.contains(call)) {
            problems.push(format!("{path}:{at}: SQL belongs in the feature's store.rs or queries.rs"));
        }
        if GLOBAL_STATE.iter().any(|global| line.contains(global)) {
            problems.push(format!("{path}:{at}: no global state. Let a service own it and pass it in"));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [String; 0] = [];

    #[test]
    fn sql_stays_in_the_store() {
        let sql = "fn f() { tx.execute(\"DELETE FROM agents\", []); }";
        assert_eq!(check_file("crates/features/agents/src/commands/stop.rs", sql).len(), 1);
        assert_eq!(check_file("crates/features/agents/src/store.rs", sql), NONE);
        assert_eq!(check_file("crates/features/agents/tests/stop.rs", sql), NONE);
    }

    #[test]
    fn rejects_global_state_vague_names_and_long_files() {
        assert_eq!(check_file("crates/hub/src/app.rs", "static X: OnceLock<u8> = OnceLock::new();").len(), 1);
        assert_eq!(check_file("crates/hub/src/shutdown.rs", "").len(), 1);
        assert_eq!(check_file("crates/hub/src/app.rs", &"\n".repeat(401)).len(), 1);
    }

    #[test]
    fn test_modules_and_comments_are_exempt() {
        let text = "// OnceLock<u8> is not allowed\n#[cfg(test)]\nmod tests { static X: OnceLock<u8>; }";
        assert_eq!(check_file("crates/hub/src/app.rs", text), NONE);
    }
}
