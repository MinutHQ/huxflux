//! The restricted process on macOS, made with Seatbelt. It can't show other folders in place of the real ones, so
//! programs see that a file exists there, but can't open it.

use std::{
    collections::BTreeSet,
    fmt::Write,
    path::{Path, PathBuf},
};

use tokio::fs;

use crate::sandbox_places::{Mount, Mounts};

pub(crate) const PROGRAM: &str = "/usr/bin/sandbox-exec";

/// Apple's starters for developer tools remember in one file for all programs where those are. Whoever could change it
/// would choose what the user starts next, so they do without.
pub(crate) const NOTHING_REMEMBERED: (&str, &str) = ("xcrun_nocache", "1");

/// Everything else is refused, such as other programs, the Keychain, the clipboard and starting apps.
const BASE: &str = r#"(version 1)
(deny default)
(allow process-exec process-fork)
(allow process-info* signal (target same-sandbox))
(allow sysctl-read ipc-posix-shm ipc-posix-sem user-preference-read)
(allow system-socket (socket-domain AF_UNIX))
(allow mach-lookup
  (global-name "com.apple.system.logger")
  (global-name "com.apple.system.notification_center")
  (global-name "com.apple.system.opendirectoryd.libinfo")
  (global-name "com.apple.system.opendirectoryd.membership")
  (global-name "com.apple.trustd.agent"))
(allow file-read-metadata)
(allow file-read* (literal "/"))
(allow file-read*
  (subpath "/System") (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/opt")
  (subpath "/Library/Apple") (subpath "/Library/Developer") (subpath "/Library/Fonts")
  (subpath "/Applications/Xcode.app") (subpath "/private/etc/ssl") (subpath "/private/var/db/timezone")
  (subpath "/private/var/db/dyld") (literal "/private/etc/hosts") (literal "/private/etc/localtime")
  (literal "/private/etc/passwd") (literal "/private/etc/shells") (literal "/private/etc/zshrc")
  (literal "/private/etc/zprofile") (literal "/private/etc/bashrc") (literal "/private/etc/profile")
  (literal "/Library/Preferences/com.apple.dt.Xcode.plist"))
(allow file-read* file-write* file-ioctl (subpath "/dev/fd")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom")
  (literal "/dev/tty") (literal "/dev/ptmx") (literal "/dev/dtracehelper") (regex #"^/dev/ttys[0-9]+$"))
(allow pseudo-tty)
"#;

/// Where the developer tools are that the user chose. Apple's own in `/usr/bin` only start the ones there.
const CHOSEN_TOOLS: &str = "/var/db/xcode_select_link";

/// The rules are about real paths, such as `/private/var` instead of `/var`, so links are replaced by what they lead to.
pub(crate) async fn real(mounts: Mounts) -> Mounts {
    let mut all = Mounts::new();
    for (path, mount) in mounts {
        let path = real_path(&path).await;
        // Two can lead to the same place. Then the stricter one counts.
        let change = all.get(&path).is_none_or(|other: &Mount| other.change) && mount.change;
        let own = all.get(&path).is_none_or(|other| other.own) && mount.own;
        all.insert(path, Mount { change, own, ..mount });
    }
    all
}

/// Also of something that isn't there yet.
pub(crate) async fn real_path(path: &Path) -> PathBuf {
    for above in path.ancestors() {
        if let (Ok(real), Ok(rest)) = (fs::canonicalize(above).await, path.strip_prefix(above)) {
            return if rest.as_os_str().is_empty() { real } else { real.join(rest) };
        }
    }
    path.to_owned()
}

/// The whole Xcode, because its tools use parts from everywhere in it.
pub(crate) async fn developer_tools() -> Option<PathBuf> {
    let tools = fs::canonicalize(CHOSEN_TOOLS).await.ok()?;
    let app = tools.ancestors().find(|folder| folder.extension().is_some_and(|extension| extension == "app"));
    Some(app.unwrap_or(&tools).to_owned())
}

/// `ports` lead to the proxy and to the hub's tools, `sockets` to other things outside. There is no other network.
pub(crate) fn profile(mounts: &Mounts, sockets: &BTreeSet<PathBuf>, ports: &[u16]) -> String {
    let mut profile = BASE.to_owned();
    let mut add = |rule: std::fmt::Arguments<'_>| _ = writeln!(profile, "{rule}");
    // The last rule that fits decides, and folders come before what is in them.
    for (path, Mount { change, .. }) in mounts {
        let path = quoted(path);
        add(format_args!("(allow file-read* (subpath {path}))"));
        if *change {
            add(format_args!("(allow file-write* (subpath {path}))"));
        } else {
            add(format_args!("(deny file-write* (subpath {path}))"));
        }
    }
    for (path, mount) in mounts {
        // Whoever moves or deletes a folder does the same to what is protected in it.
        let holds_others = mounts.keys().any(|other| other != path && other.starts_with(path));
        if mount.change && !mount.own && holds_others {
            add(format_args!("(deny file-write-unlink (literal {}))", quoted(path)));
        }
    }
    for socket in sockets {
        add(format_args!("(allow network-outbound (remote unix-socket (path-literal {})))", quoted(socket)));
    }
    for port in ports {
        add(format_args!("(allow network-outbound (remote ip \"localhost:{port}\"))"));
    }
    profile
}

fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{path}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn links_are_replaced_and_the_stricter_rule_counts() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("real/hooks")).await.unwrap();
        fs::symlink(root.join("real"), root.join("link")).await.unwrap();
        let mount = |path: &str, change| (root.join(path), Mount::new(root.join(path), change));
        for closed in ["link/hooks", "real/hooks"] {
            let other = if closed == "link/hooks" { "real/hooks" } else { "link/hooks" };
            let mounts =
                real(Mounts::from([mount("link", true), mount(closed, false), mount(other, true)])).await;
            let found: Vec<_> = mounts.iter().map(|(path, mount)| (path.clone(), mount.change)).collect();
            assert_eq!(found, [(root.join("real"), true), (root.join("real/hooks"), false)]);
        }
        assert_eq!(real_path(&root.join("link/new/file")).await, root.join("real/new/file"));
    }

    #[test]
    fn nothing_is_allowed_that_is_not_named() {
        let mount = |path: &str, change| (path.into(), Mount::new(path.into(), change));
        let mounts = Mounts::from([
            mount("/w", true),
            mount("/w/.git", true),
            mount("/w/.git/hooks", false),
            mount("/a \"b\"", false),
        ]);
        let profile = profile(&mounts, &BTreeSet::from(["/s/1".into()]), &[4000]);
        assert!(profile.starts_with("(version 1)\n(deny default)\n"));
        let rules: Vec<_> = profile.strip_prefix(BASE).unwrap().lines().collect();
        assert_eq!(
            rules,
            [
                r#"(allow file-read* (subpath "/a \"b\""))"#,
                r#"(deny file-write* (subpath "/a \"b\""))"#,
                r#"(allow file-read* (subpath "/w"))"#,
                r#"(allow file-write* (subpath "/w"))"#,
                r#"(allow file-read* (subpath "/w/.git"))"#,
                r#"(allow file-write* (subpath "/w/.git"))"#,
                r#"(allow file-read* (subpath "/w/.git/hooks"))"#,
                r#"(deny file-write* (subpath "/w/.git/hooks"))"#,
                r#"(deny file-write-unlink (literal "/w"))"#,
                r#"(deny file-write-unlink (literal "/w/.git"))"#,
                r#"(allow network-outbound (remote unix-socket (path-literal "/s/1")))"#,
                r#"(allow network-outbound (remote ip "localhost:4000"))"#,
            ]
        );
        assert_eq!(profile.matches('(').count(), profile.matches(')').count());
        for open in ["(allow default)", "(allow network*)", "(allow mach-lookup)", "SecurityServer"] {
            assert!(!profile.contains(open), "{open}");
        }
    }
}
