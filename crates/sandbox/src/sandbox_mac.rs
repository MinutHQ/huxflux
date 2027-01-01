//! The restricted process on macOS, made with Seatbelt. It can't show other folders in place of the real ones, so
//! programs see that a file exists there, but can't open it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::{Path, PathBuf},
};

use tokio::fs;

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
  (literal "/private/etc/zprofile") (literal "/private/etc/bashrc") (literal "/private/etc/profile")
  (literal "/Library/Preferences/com.apple.dt.Xcode.plist"))
(allow file-read* file-write* file-ioctl (subpath "/dev/fd")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom")
  (literal "/dev/tty") (literal "/dev/ptmx") (literal "/dev/dtracehelper") (regex #"^/dev/ttys[0-9]+$"))
(allow pseudo-tty)
"#;

/// Where the developer tools can be. The first is what the user chose.
const TOOLS: [&str; 3] = [
    "/var/db/xcode_select_link",
    "/Applications/Xcode.app/Contents/Developer",
    "/Library/Developer/CommandLineTools",
];

/// Apple's own programs in `/usr/bin` search for these each time. Remembering them takes a file that all programs of the
/// user trust, so nobody with limits may change it.
pub(crate) struct DeveloperTools {
    /// The whole Xcode, because its tools use parts from everywhere in it.
    pub(crate) all: PathBuf,
    programs: Vec<PathBuf>,
    system: Option<PathBuf>,
}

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

impl DeveloperTools {
    pub(crate) async fn find() -> Option<Self> {
        for folder in TOOLS {
            if let Ok(folder) = fs::canonicalize(folder).await
                && let Some(tools) = Self::in_folder(&folder).await
            {
                return Some(tools);
            }
        }
        None
    }

    async fn in_folder(folder: &Path) -> Option<Self> {
        let programs = existing(folder, &["usr/bin", "Toolchains/XcodeDefault.xctoolchain/usr/bin"]).await;
        let systems = ["Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk", "SDKs/MacOSX.sdk"];
        let app =
            folder.ancestors().find(|above| above.extension().is_some_and(|extension| extension == "app"));
        (!programs.is_empty()).then_some(Self {
            all: app.unwrap_or(folder).to_owned(),
            programs,
            system: existing(folder, &systems).await.into_iter().next(),
        })
    }

    /// Only in place of Apple's starters, so what the user installed still comes first.
    pub(crate) fn add_to(&self, environment: &mut BTreeMap<String, String>) {
        let path = environment.entry("PATH".into()).or_insert_with(|| "/usr/bin:/bin:/usr/sbin:/sbin".into());
        let mut folders: Vec<_> = path.split(':').map(ToOwned::to_owned).collect();
        let at = folders.iter().position(|folder| folder == "/usr/bin").unwrap_or(folders.len());
        folders.splice(at..at, self.programs.iter().map(|folder| folder.to_string_lossy().into_owned()));
        *path = folders.join(":");
        if let Some(system) = &self.system {
            environment.entry("SDKROOT".into()).or_insert_with(|| system.to_string_lossy().into_owned());
        }
    }
}

async fn existing(folder: &Path, names: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for name in names {
        let path = folder.join(name);
        if fs::metadata(&path).await.is_ok() {
            found.push(path);
        }
    }
    found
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

    #[tokio::test]
    async fn developer_tools_come_after_what_the_user_installed() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Xcode_1.app");
        let tools = app.join("Contents/Developer");
        assert!(DeveloperTools::in_folder(&tools).await.is_none());
        let system = tools.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk");
        fs::create_dir_all(tools.join("usr/bin")).await.unwrap();
        fs::create_dir_all(&system).await.unwrap();
        let found = DeveloperTools::in_folder(&tools).await.unwrap();
        assert_eq!(found.all, app);
        let programs = tools.join("usr/bin").to_string_lossy().into_owned();
        for (before, after) in [
            ("/opt/homebrew/bin:/usr/bin:/bin", format!("/opt/homebrew/bin:{programs}:/usr/bin:/bin")),
            ("/opt/homebrew/bin", format!("/opt/homebrew/bin:{programs}")),
        ] {
            let mut environment = BTreeMap::from([("PATH".to_owned(), before.to_owned())]);
            found.add_to(&mut environment);
            assert_eq!(environment["PATH"], after);
            assert_eq!(environment["SDKROOT"], system.to_string_lossy());
        }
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
