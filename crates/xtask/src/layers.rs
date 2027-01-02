//! Which crate may depend on which.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, ensure};
use serde_json::Value;

/// A crate may depend only on crates earlier in this list.
const HUB_SIDE: &[&str] = &[
    // An open protocol that others use too, so it may not depend on anything of ours.
    "commonartifacts",
    "kernel",
    "documents",
    "tunnel",
    "protocol",
    // Programs on the disk and on the network. The program and other machines use it too.
    "releases",
    // What a process leaves behind when it ends unexpectedly. The runner uses it too.
    "blackbox",
    "store",
    "web",
    "policy",
    "profiles",
    "access",
    "remote",
    "decisions",
    "tools",
    "plugins",
    "machines",
    "crashes",
    "sandboxes",
    "files",
    "workspaces",
    "agents",
    "usage",
    "sites",
    "workbench",
    "previews",
    "artifacts",
    "editing",
    "pulls",
    "tasks",
    "projects",
    "placement",
    "attention",
    "notifications",
    "connections",
    "exchange",
    // Moves an earlier version's data into the features before it.
    "importer",
    // Looks for new versions of everything before it.
    "updates",
    // Behind the code host standard, so only the hub may know it.
    "github",
    // Behind the standard for deciders, for the same reason.
    "jev",
    // Behind the notification standard, for the same reason.
    "push",
    // Behind the standard for sandboxes. The program gives it to the hub.
    "docker",
    "hub",
];

/// Crates that own data and rules, and follow the feature layout.
pub(crate) const FEATURES: &[&str] = &[
    "policy",
    "profiles",
    "access",
    "decisions",
    "tools",
    "plugins",
    "machines",
    "crashes",
    "sandboxes",
    "files",
    "workspaces",
    "agents",
    "usage",
    "sites",
    "workbench",
    "previews",
    "artifacts",
    "editing",
    "pulls",
    "tasks",
    "projects",
    "placement",
    "attention",
    "notifications",
    "remote",
    "connections",
    "exchange",
    "importer",
    "updates",
];

/// These run outside the hub and must never pull in its code.
const RUNNER_SIDE: &[(&str, &[&str])] = &[
    ("computer", &[]),
    // It passes on what it can't read, so there is nothing about the hub that it could need.
    ("relay", &["kernel"]),
    // It passes on what it can't read too, and hubs reach it only through a standard.
    ("phones", &["kernel"]),
    // It runs in a web page.
    ("browser", &["kernel", "tunnel"]),
    // It runs in servers of others, which have no hub.
    ("merging", &["kernel", "documents"]),
    // It runs in an app, and knows the hub only by its API.
    ("viewer", &["kernel", "tunnel"]),
    ("sdk", &["kernel", "computer", "tunnel", "viewer"]),
    ("bindings", &["sdk"]),
    // It runs in an agent's shell, so it may not know anything that belongs to the user.
    ("hux", &[]),
    ("vcs", &["kernel", "protocol"]),
    ("git", &["kernel", "protocol", "vcs"]),
    ("watcher", &["kernel", "protocol"]),
    ("processes", &[]),
    ("live", &["kernel", "protocol"]),
    ("harness", &["kernel", "protocol"]),
    ("sandbox", &["kernel", "protocol", "hux"]),
    ("pages", &["kernel", "protocol", "live", "hux", "sandbox"]),
    ("chrome", &["kernel", "protocol", "hux", "pages"]),
    (
        "runner",
        &[
            "kernel",
            "computer",
            "protocol",
            "blackbox",
            "vcs",
            "git",
            "watcher",
            "processes",
            "live",
            "harness",
            "hux",
            "sandbox",
            "pages",
            "chrome",
        ],
    ),
];

const UNRESTRICTED: &[&str] = &["cli", "e2e", "example", "hostkit", "testkit", "xtask"];

/// Crate name to the Huxflux crates it uses at runtime, without the `huxflux-` prefix.
pub(crate) type Workspace = BTreeMap<String, Vec<String>>;

pub(crate) fn read_workspace(root: &Path) -> anyhow::Result<Workspace> {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version=1", "--locked"])
        .current_dir(root)
        .output()?;
    ensure!(output.status.success(), "cargo metadata: {}", String::from_utf8_lossy(&output.stderr));
    parse(&serde_json::from_slice(&output.stdout)?).context("unexpected cargo metadata format")
}

fn parse(metadata: &Value) -> Option<Workspace> {
    let short = |value: &Value| Some(value.get("name")?.as_str()?.strip_prefix("huxflux-")?.to_owned());
    metadata
        .get("packages")?
        .as_array()?
        .iter()
        .map(|package| {
            let dependencies = package.get("dependencies")?.as_array()?;
            let runtime = dependencies.iter().filter(|d| d.get("kind").is_some_and(Value::is_null));
            Some((short(package)?, runtime.filter_map(short).collect()))
        })
        .collect()
}

pub(crate) fn check(workspace: &Workspace) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, dependencies) in workspace {
        if UNRESTRICTED.contains(&name.as_str()) {
            continue;
        }
        let Some(allowed) = allowed(name) else {
            problems
                .push(format!("crate `{name}` has no place in the layer list in crates/xtask/src/layers.rs"));
            continue;
        };
        for dependency in dependencies.iter().filter(|d| !allowed.contains(&d.as_str())) {
            problems.push(format!("crate `{name}` may not depend on `{dependency}`"));
        }
    }
    problems
}

fn allowed(name: &str) -> Option<&'static [&'static str]> {
    if let Some((_, allowed)) = RUNNER_SIDE.iter().find(|(krate, _)| *krate == name) {
        return Some(allowed);
    }
    let position = HUB_SIDE.iter().position(|krate| *krate == name)?;
    HUB_SIDE.get(..position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(name: &str, dependency: &str) -> usize {
        check(&Workspace::from([(name.into(), vec![dependency.into()])])).len()
    }

    #[test]
    fn dependencies_point_one_way() {
        assert_eq!(problems("agents", "store"), 0);
        assert_eq!(problems("store", "agents"), 1);
        assert_eq!(problems("agents", "agents"), 1);
    }

    #[test]
    fn runner_cannot_use_hub_code() {
        assert_eq!(problems("runner", "harness"), 0);
        assert_eq!(problems("runner", "store"), 1);
        assert_eq!(problems("agents", "runner"), 1);
    }

    #[test]
    fn new_crates_must_be_placed() {
        assert_eq!(problems("mystery", "kernel"), 1);
    }

    #[test]
    fn test_only_dependencies_are_ignored() {
        let metadata = serde_json::json!({ "packages": [{ "name": "huxflux-store", "dependencies": [
            { "name": "huxflux-kernel", "kind": null }, { "name": "huxflux-hub", "kind": "dev" },
            { "name": "serde", "kind": null },
        ]}]});
        let expected = Workspace::from([("store".into(), vec!["kernel".into()])]);
        assert_eq!(parse(&metadata), Some(expected));
    }
}
