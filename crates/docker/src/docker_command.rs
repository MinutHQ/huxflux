//! What to tell Docker. Pure.

use std::{collections::BTreeMap, path::Path};

use huxflux_kernel::SandboxId;

pub(crate) const HOME: &str = "/home/agent";
pub(crate) const DOORS: &str = "/run/huxflux";
/// Where a sandbox finds the logins that all of them share, in a folder for each coding agent.
pub const LOGINS: &str = "/run/logins";
pub(crate) const PROGRAMS: &str = "/opt/huxflux";
/// Which containers are sandboxes. Its value is the sandbox's ID.
pub(crate) const LABEL: &str = "dev.huxflux.sandbox";

/// No container may start without every one of these.
const LIMITS: [&str; 11] = [
    "--network=none",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
    "--pids-limit=4096",
    "--restart=no",
    "--ipc=private",
    "--init",
    "--detach",
    "--tmpfs=/tmp:exec,mode=1777",
    // Some coding agents make a lock next to the folder of their login.
    "--tmpfs=/run/logins:mode=1777",
    // Some coding agents encrypt their login with this name.
    "--hostname=huxflux",
];

pub(crate) fn container(id: SandboxId) -> String {
    format!("huxflux-{id}")
}

/// A folder that all sandboxes share. An agent can put anything there, so it holds nothing but a login.
#[derive(Clone, Debug)]
pub struct Login {
    /// Of the coding agent.
    pub name: String,
    /// Folders in it that stay empty in every sandbox.
    pub closed: Vec<String>,
}

pub(crate) struct Plan<'a> {
    pub(crate) id: SandboxId,
    pub(crate) image: &'a str,
    /// The user's own, so that files outside belong to them and nothing runs as root.
    pub(crate) user: (u32, u32),
    /// With `home` and `doors` in it.
    pub(crate) folder: &'a Path,
    pub(crate) programs: &'a Path,
    pub(crate) environment: &'a BTreeMap<String, String>,
    pub(crate) logins: &'a [Login],
    /// Has a folder for each of them, and an empty one.
    pub(crate) logins_folder: &'a Path,
}

/// Can't be the name of a coding agent.
pub(crate) const EMPTY: &str = ".empty";

/// `None` if a folder has a name that Docker would misread.
pub(crate) fn run(plan: &Plan<'_>) -> Option<Vec<String>> {
    let mount = |from: &Path, to: &str, more: &str| {
        // A comma would start another option, such as one that makes it writable.
        let from = from.to_str().filter(|from| !from.contains([',', '"', '\n']))?;
        Some(format!("--mount=type=bind,source={from},target={to}{more}"))
    };
    let (user, group) = plan.user;
    let mut arguments = vec!["run".to_owned()];
    arguments.extend(LIMITS.map(Into::into));
    arguments.extend([
        format!("--name={}", container(plan.id)),
        format!("--label={LABEL}={}", plan.id),
        format!("--user={user}:{group}"),
        format!("--workdir={HOME}"),
        mount(&plan.folder.join("home"), HOME, "")?,
        mount(&plan.folder.join("doors"), DOORS, ",readonly")?,
        mount(plan.programs, PROGRAMS, ",readonly")?,
        format!("--env=HOME={HOME}"),
    ]);
    for login in plan.logins {
        let inside = format!("{LOGINS}/{}", login.name);
        arguments.push(mount(&plan.logins_folder.join(&login.name), &inside, "")?);
        for closed in &login.closed {
            let empty = plan.logins_folder.join(EMPTY);
            arguments.push(mount(&empty, &format!("{inside}/{closed}"), ",readonly")?);
        }
    }
    arguments.extend(plan.environment.iter().map(|(name, value)| format!("--env={name}={value}")));
    arguments.extend([format!("--entrypoint={PROGRAMS}/hux"), plan.image.to_owned()]);
    Some(arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(folder: &str) -> Option<Vec<String>> {
        let environment = [("A".to_owned(), "b c".to_owned())].into();
        let (folder, programs) = (Path::new(folder), Path::new("/opt/x"));
        let id = SandboxId::generate();
        let logins = [Login { name: "claude".into(), closed: vec!["plugins".into()] }];
        run(&Plan {
            id,
            image: "image:1",
            user: (1000, 1001),
            folder,
            programs,
            environment: &environment,
            logins: &logins,
            logins_folder: Path::new("/logins"),
        })
    }

    #[test]
    fn it_has_no_network_no_rights_and_only_its_own_folders() {
        let arguments = arguments("/data").unwrap();
        for limit in LIMITS {
            assert!(arguments.iter().any(|argument| argument == limit), "{limit}");
        }
        let mounts: Vec<_> = arguments.iter().filter(|argument| argument.starts_with("--mount")).collect();
        assert_eq!(
            mounts,
            [
                "--mount=type=bind,source=/data/home,target=/home/agent",
                "--mount=type=bind,source=/data/doors,target=/run/huxflux,readonly",
                "--mount=type=bind,source=/opt/x,target=/opt/huxflux,readonly",
                "--mount=type=bind,source=/logins/claude,target=/run/logins/claude",
                "--mount=type=bind,source=/logins/.empty,target=/run/logins/claude/plugins,readonly",
            ]
        );
        assert!(arguments.contains(&"--user=1000:1001".to_owned()));
        assert!(arguments.contains(&"--env=A=b c".to_owned()));
        assert_eq!(arguments.last().unwrap(), "image:1");
    }

    #[test]
    fn a_folder_can_not_add_options() {
        assert_eq!(arguments("/a,target=/etc"), None);
    }
}
