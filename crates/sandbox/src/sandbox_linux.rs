//! The restricted process on Linux, made with bubblewrap: a view of the disk with only the chosen folders, and a
//! network with nothing in it.

use std::path::{Path, PathBuf};

use crate::sandbox_places::{Mount, Mounts};

/// Where programs and their libraries are. Everyone on the machine can read these.
const SYSTEM: [&str; 11] =
    ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/opt", "/nix", "/gnu", "/snap"];

/// Only what programs need from there, because some keep passwords in the rest.
const SETTINGS: [&str; 33] = [
    "alternatives",
    "bash.bashrc",
    "bashrc",
    "ca-certificates",
    "ca-certificates.conf",
    "crypto-policies",
    "debian_version",
    "fonts",
    "gitconfig",
    "group",
    "hosts",
    "java",
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "locale.alias",
    "locale.conf",
    "localtime",
    "lsb-release",
    "magic",
    "mime.types",
    "nsswitch.conf",
    "os-release",
    "passwd",
    "pki",
    "profile",
    "profile.d",
    "protocols",
    "services",
    "ssl",
    "static",
    "terminfo",
    "timezone",
];

/// Every one of these must work, or the program doesn't start.
pub(crate) const LIMITS: [&str; 7] = [
    "--unshare-all",
    "--unshare-user",
    // With more of them inside, a program could undo what is read-only here.
    NO_SANDBOXES,
    "--cap-drop",
    "ALL",
    "--die-with-parent",
    // Without this, it could type into the terminal that started Huxflux.
    NEW_SESSION,
];

const NO_SANDBOXES: &str = "--disable-userns";

/// A browser refuses to make sandboxes as root, which it is in here if Huxflux is that outside.
pub(crate) fn let_make_sandboxes(arguments: &mut Vec<String>) {
    arguments.retain(|argument| argument != NO_SANDBOXES);
    arguments.splice(0..0, ["--uid", "1000", "--gid", "1000"].map(Into::into));
}

pub(crate) const NO_BROWSERS: &str = "This system doesn't let a browser make its own sandbox inside of a restricted \
    process, and Huxflux doesn't start one without. On Ubuntu, see \"Browsers\" in \
    crates/sandbox/README.md for a rule that allows it.";

pub(crate) const NEW_SESSION: &str = "--new-session";

/// What `/bin` and the like are on this machine: folders, or links into `/usr`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Folder(PathBuf),
    Link { at: PathBuf, to: PathBuf },
}

pub(crate) async fn system() -> Vec<System> {
    let mut found = Vec::new();
    for at in SYSTEM.map(PathBuf::from) {
        if let Ok(to) = tokio::fs::read_link(&at).await {
            found.push(System::Link { at, to });
        } else if at.is_dir() {
            found.push(System::Folder(at));
        }
    }
    let etc = Path::new("/etc");
    found.extend(
        SETTINGS.map(|name| etc.join(name)).into_iter().filter(|path| path.exists()).map(System::Folder),
    );
    found
}

/// The arguments for `bwrap`, up to the program to run.
pub(crate) fn arguments(system: &[System], mounts: &Mounts, folder: &Path) -> Vec<String> {
    let mut arguments: Vec<String> = LIMITS.map(Into::into).into();
    let mut add = |option: &str, paths: &[&Path]| {
        arguments.push(option.into());
        arguments.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    };
    for part in system {
        match part {
            System::Folder(path) => add("--ro-bind", &[path, path]),
            System::Link { at, to } => add("--symlink", &[to, at]),
        }
    }
    add("--proc", &[Path::new("/proc")]);
    add("--dev", &[Path::new("/dev")]);
    for (path, Mount { source, change, optional, .. }) in mounts {
        let option = match (change, optional) {
            (true, _) => "--bind",
            (false, false) => "--ro-bind",
            (false, true) => "--ro-bind-try",
        };
        add(option, &[source, path]);
    }
    add("--remount-ro", &[Path::new("/")]);
    add("--chdir", &[folder]);
    arguments.push("--".into());
    arguments
}

/// Why `bwrap` doesn't work here, from what it said.
pub(crate) fn explained(problem: &str) -> String {
    let known = [
        (
            "disable-userns",
            "The installed bubblewrap is too old. Update it to 0.8 or later, for example with a newer version of \
             the system.",
        ),
        (
            "uid map",
            "This system doesn't let bubblewrap work. On Ubuntu 24.04, run `sudo apt install \
             apparmor-profiles`, copy /usr/share/apparmor/extra-profiles/bwrap-userns-restrict to \
             /etc/apparmor.d/, and run `sudo systemctl reload apparmor`.",
        ),
        (
            "namespace",
            "This system doesn't let programs without special rights make namespaces, which the restricted process \
             needs. This is common inside containers. Turn that on, or choose another way to run agents.",
        ),
    ];
    let known = known.iter().find(|(part, _)| problem.contains(part)).map(|(_, text)| (*text).to_owned());
    known.unwrap_or_else(|| format!("bubblewrap doesn't work here: {}", problem.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_before_what_is_in_them() {
        let mount = |path: &str, change| (path.into(), Mount::new(path.into(), change));
        let mounts = Mounts::from([mount("/w/.git/hooks", false), mount("/w", true), mount("/w/.git", true)]);
        let system =
            [System::Folder("/usr".into()), System::Link { at: "/bin".into(), to: "usr/bin".into() }];
        let arguments = arguments(&system, &mounts, Path::new("/w")).join(" ");
        assert_eq!(
            arguments,
            "--unshare-all --unshare-user --disable-userns --cap-drop ALL --die-with-parent --new-session \
             --ro-bind /usr /usr --symlink usr/bin /bin --proc /proc --dev /dev --bind /w /w \
             --bind /w/.git /w/.git --ro-bind /w/.git/hooks /w/.git/hooks --remount-ro / --chdir /w --"
        );
    }

    #[test]
    fn what_bubblewrap_says_becomes_something_to_do() {
        assert!(explained("bwrap: Unknown option --disable-userns").contains("too old"));
        assert!(explained("bwrap: setting up uid map: Permission denied").contains("apparmor"));
        assert!(explained("bwrap: No permissions to create new namespace").contains("containers"));
        assert!(explained("bwrap: other\n").ends_with("bwrap: other"));
    }
}
