//! `cargo xtask` checks the structure rules in plans/002-server-architecture.md.

#![expect(clippy::disallowed_methods, reason = "a short script has no worker threads to block")]

mod described;
mod layers;
mod sources;
mod tested;

use std::{path::Path, process::ExitCode};

#[expect(clippy::print_stdout, clippy::print_stderr, reason = "this is a command-line tool")]
fn main() -> anyhow::Result<ExitCode> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let mut problems = layers::check(&layers::read_workspace(&root)?);
    problems.extend(sources::check(&root)?);
    problems.extend(tested::check(&root)?);
    problems.extend(described::check(&root)?);
    if problems.is_empty() {
        println!("Structure checks passed.");
        return Ok(ExitCode::SUCCESS);
    }
    for problem in &problems {
        eprintln!("error: {problem}");
    }
    eprintln!("{} structure problem(s). The rules are in plans/002-server-architecture.md.", problems.len());
    Ok(ExitCode::FAILURE)
}
