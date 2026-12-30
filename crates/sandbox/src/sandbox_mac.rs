//! The restricted process on macOS, made with Seatbelt. It can't show other folders in place of the real ones, so
//! programs see that a file exists there, but can't open it.

use std::{fmt::Write, path::Path};

use crate::sandbox_places::{Mount, Mounts};

pub(crate) const PROGRAM: &str = "/usr/bin/sandbox-exec";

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
  (literal "/private/etc/zprofile") (literal "/private/etc/bashrc") (literal "/private/etc/profile"))
(allow file-read* file-write* file-ioctl (subpath "/dev/fd")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom")
  (literal "/dev/tty") (literal "/dev/ptmx") (literal "/dev/dtracehelper") (regex #"^/dev/ttys[0-9]+$"))
(allow pseudo-tty)
"#;

/// `ports` lead to the proxy and to the hub's tools, `sockets` to other things outside. There is no other network.
pub(crate) fn profile(mounts: &Mounts, sockets: &[&Path], ports: &[u16]) -> String {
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

    #[test]
    fn nothing_is_allowed_that_is_not_named() {
        let mount = |path: &str, change| (path.into(), Mount { source: path.into(), change, own: false });
        let mounts = Mounts::from([
            mount("/w", true),
            mount("/w/.git", true),
            mount("/w/.git/hooks", false),
            mount("/a \"b\"", false),
        ]);
        let profile = profile(&mounts, &[Path::new("/s/1")], &[4000]);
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
