//! The browser next to our limits, for a Mac, where its own sandbox doesn't work inside of them. It has the user's
//! rights, so it gets a new profile, one way out, and orders only from this process.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use huxflux_kernel::{Error, Result};
use huxflux_sandbox::{Outlet, Rules};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    fs,
    process::{Child, Command},
    sync::mpsc,
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::{
    pages_hold::Acts,
    pages_line::{Event, Fault, Line},
    pages_tabs::Todo,
    pages_view::Taken,
};

/// The first start of a browser reads a lot from the disk.
const STARTING: Duration = Duration::from_secs(45);
/// Old ones have holes that everyone knows. Raise it from time to time, to the extended stable one before the last.
const OLDEST: u32 = 152;
/// For the browser to end by itself after its connection closed.
const ENDING: Duration = Duration::from_secs(3);
const AT_ONCE: usize = 64;
/// Never full, because a browser sends only two before one is confirmed.
const PICTURES: usize = 16;

/// The browser listens at 3 and answers at 4. Nothing else of it is heard, and it can't ask anyone.
const START: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null"#;

/// None of these may weaken the browser's own sandbox, which is all that protects the user's files from a page.
const SWITCHES: [&str; 27] = [
    "--headless=new",
    "--remote-debugging-pipe",
    // Without these, some of what it does goes around the proxy.
    "--proxy-bypass-list=<-loopback>",
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
    "--webrtc-ip-handling-policy=disable_non_proxied_udp",
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    "--disable-quic",
    // What it does for itself and not for a page. `MediaRouter` looks for televisions in the user's network.
    "--disable-features=MediaRouter,DialMediaRouteProvider,HttpsUpgrades,HttpsFirstBalancedMode,\
     HttpsFirstBalancedModeAutoEnable,OptimizationHints,Translate,\
     AutofillServerCommunication,NetworkTimeServiceQuerying,PreconnectToSearch",
    "--disable-background-networking",
    "--disable-breakpad",
    "--disable-client-side-phishing-detection",
    "--disable-component-extensions-with-background-pages",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-domain-reliability",
    "--disable-extensions",
    "--disable-sync",
    "--disable-updater-scheduler",
    "--metrics-recording-only",
    "--no-default-browser-check",
    "--no-first-run",
    "--no-pings",
    // The real ones would ask the user for a password.
    "--password-store=basic",
    "--use-mock-keychain",
    "--mute-audio",
    "--hide-scrollbars",
    "--window-size=1280,800",
];

/// Ends with this, and leaves nothing behind.
pub(crate) struct Beside {
    pub(crate) acts: Acts,
    tasks: JoinSet<()>,
    running: Option<(Child, TempDir, Outlet)>,
}

/// What can be shown. Everything else is closed.
const WEB: [&str; 5] = ["about:*", "blob:*", "data:*", "http://*", "https://*"];

/// What a page could otherwise ask the user for. 2 is no.
fn preferences() -> Value {
    let closed = [
        "automatic_downloads",
        "bluetooth_guard",
        "clipboard",
        "file_system_read_guard",
        "file_system_write_guard",
        "geolocation",
        "hid_guard",
        "local_fonts",
        "media_stream_camera",
        "media_stream_mic",
        "midi_sysex",
        "notifications",
        "serial_guard",
        "usb_guard",
        "window_placement",
    ];
    let closed: serde_json::Map<_, _> = closed.iter().map(|name| ((*name).into(), json!(2))).collect();
    json!({
        "dns_over_https": { "mode": "off" },
        "download_restrictions": 3,
        // Or it asks before each page without encryption, and nobody could answer.
        "https_first_balanced_mode_enabled": false,
        "https_only_mode_enabled": false,
        "hardware": { "screen_capture_enabled": false },
        "net": { "network_prediction_options": 2 },
        // Made for companies. It keeps files closed a second time, and no link starts the user's mail program, which
        // Chrome otherwise does without asking.
        "policy": { "url_allowlist": WEB, "url_blocklist": ["*"] },
        "printing": { "enabled": false },
        "profile": { "default_content_setting_values": closed },
        "webrtc": { "ip_handling_policy": "disable_non_proxied_udp" },
    })
}

/// Deletes what an earlier run left in `folder` because it was killed. `own` belongs to this run.
pub async fn clear_left(folder: &Path, own: &Path) {
    // Its browser can still be ending, and write something.
    for _ in 0..20 {
        let Ok(mut entries) = fs::read_dir(folder).await else { return };
        let mut is_left = false;
        while let Ok(Some(entry)) = entries.next_entry().await {
            if entry.path() != own {
                fs::remove_dir_all(entry.path()).await.ok();
                is_left = true;
            }
        }
        if !is_left {
            return;
        }
        sleep(Duration::from_millis(500)).await;
    }
}

impl Beside {
    /// Needs the real program. `scratch` is where its profile goes.
    pub(crate) async fn start(
        browser: &Path,
        scratch: &Path,
        rules: Rules,
    ) -> Result<(Self, mpsc::Receiver<Taken>)> {
        fs::create_dir_all(scratch).await?;
        let folder = own_folder(&fs::canonicalize(scratch).await?)?;
        let (home, profile) = (folder.path().join("home"), folder.path().join("profile"));
        fs::create_dir(&home).await?;
        fs::create_dir_all(profile.join("Default")).await?;
        fs::write(profile.join("Default/Preferences"), preferences().to_string()).await?;
        let outlet = Outlet::open(rules).await?;
        let mut child = command(browser, &home, &profile, outlet.port).spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Error::internal(std::io::Error::other("the browser has no pipes")));
        };
        let (line, writer) = Line::new(input);
        let acts = Acts::new(line.clone());
        let (pictures, taken) = mpsc::channel(PICTURES);
        let (todos, mut waiting) = mpsc::channel(AT_ONCE);
        let tabs = std::sync::Arc::clone(&acts.tabs);
        let mut tasks = JoinSet::new();
        let heard = move |event: Event| {
            let mut todo = Todo::Nothing;
            tabs.send_modify(|tabs| todo = tabs.heard(event));
            match todo {
                Todo::Nothing => {}
                Todo::Picture { session, picture } => _ = pictures.try_send(Taken { session, picture }),
                // One that doesn't fit stays as it is. Its tab waits, and does nothing.
                todo => _ = todos.try_send(todo),
            }
        };
        let watching = acts.clone();
        tasks.spawn(async move {
            // Whichever ends first closes the connection, which ends the browser.
            tokio::select! {
                () = writer => {}
                () = line.read(output, heard) => {}
                () = watching.until(|tabs| tabs.wrong.is_some()) => {}
            }
            line.close();
        });
        let doing = acts.clone();
        tasks.spawn(async move {
            let mut all = JoinSet::new();
            while let Some(todo) = waiting.recv().await {
                let acts = doing.clone();
                all.spawn(async move { acts.do_for(todo).await });
                while all.try_join_next().is_some() {}
            }
        });
        let started = Self { acts, tasks, running: Some((child, folder, outlet)) };
        let failed = |why: &str| Error::conflict("browser_unavailable", why);
        match timeout(STARTING, started.settle()).await {
            Ok(Ok(true)) => Ok((started, taken)),
            Ok(Ok(false)) => Err(failed(NOT_OURS)),
            Ok(Err(Fault::Said(why))) => Err(failed(&format!("The browser can't be used: {why}"))),
            Ok(Err(Fault::Gone)) => Err(failed("The browser ended right after its start.")),
            Err(_) => Err(failed("The browser didn't start in time.")),
        }
    }

    async fn check_version(&self) -> std::result::Result<(), Fault> {
        let version = self.acts.line.ask("", "Browser.getVersion", json!({})).await?;
        let product = version.get("product").and_then(Value::as_str).unwrap_or_default();
        if is_recent(product) { Ok(()) } else { Err(Fault::said(TOO_OLD)) }
    }

    /// Whether it does what its switches say. Someone who manages this computer can have other plans.
    async fn settle(&self) -> std::result::Result<bool, Fault> {
        let Self { acts, running, .. } = self;
        let Some((.., outlet)) = running else { return Ok(false) };
        self.check_version().await?;
        acts.line.ask("", "Browser.setDownloadBehavior", json!({ "behavior": "deny" })).await?;
        let filter = json!([{ "type": "page" }, { "exclude": true }]);
        let attach =
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": filter });
        acts.line.ask("", "Target.setAutoAttach", attach).await?;
        acts.until(|tabs| tabs.tab().is_some_and(|tab| tab.is_ready)).await;
        for trial in outlet.trials() {
            match acts.open(&trial).await {
                Err(Fault::Said(_)) => return Ok(false),
                opened => _ = opened?,
            }
        }
        acts.renew().await?;
        Ok(outlet.is_used())
    }

    /// Why it ended, if it says so.
    pub(crate) fn wrong(&self) -> Option<&'static str> {
        self.acts.tabs.borrow().wrong
    }
}

const NOT_OURS: &str = "The browser on this computer doesn't keep to the limits of an agent, so it was closed. Someone \
who manages this computer may have chosen another proxy for it.";

const TOO_OLD: &str =
    "Chrome on this computer is too old to protect it from harmful pages. Ask the user to update it.";

/// Such as `Chrome/160.0.8195.45`. One that doesn't say it isn't trusted.
fn is_recent(product: &str) -> bool {
    let major = product.split_once('/').and_then(|(_, version)| version.split('.').next());
    major.and_then(|major| major.parse().ok()).is_some_and(|major: u32| major >= OLDEST)
}

/// Only this user can open it.
fn own_folder(within: &Path) -> std::io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    builder.tempdir_in(within)
}

fn command(browser: &Path, home: &Path, profile: &Path, proxy: u16) -> Command {
    let mut own = std::ffi::OsString::from("--user-data-dir=");
    own.push(profile);
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", START])
        .arg(browser)
        .args(SWITCHES)
        .arg(format!("--proxy-server=http://127.0.0.1:{proxy}"))
        .arg(own)
        .arg("about:blank")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        // It puts a socket there, which can't be in a folder with a long name.
        .env("TMPDIR", std::env::temp_dir())
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    command
}

impl Drop for Beside {
    fn drop(&mut self) {
        // Closes the connection.
        self.tasks.abort_all();
        let Some((mut child, folder, outlet)) = self.running.take() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        runtime.spawn(async move {
            // No page can reach anything from here on.
            drop(outlet);
            if timeout(ENDING, child.wait()).await.is_err() {
                child.kill().await.ok();
            }
            remove(folder).await;
        });
    }
}

/// Other processes of the browser end a moment after the first, and can still write.
async fn remove(folder: TempDir) {
    let path: PathBuf = folder.keep();
    for _ in 0..50 {
        fs::remove_dir_all(&path).await.ok();
        sleep(Duration::from_millis(100)).await;
        if !fs::try_exists(&path).await.unwrap_or(false) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_switch_weakens_the_browser_or_opens_a_port() {
        let allowed = ["--disable-breakpad", "--disable-sync"];
        assert!(allowed.iter().all(|switch| SWITCHES.contains(switch)));
        for weak in [
            "no-sandbox",
            "sandbox",
            "single-process",
            "web-security",
            "site-isolation",
            "remote-debugging-port",
            "remote-allow-origins",
            "ignore-certificate",
            "allow-file",
            "load-extension",
            "utility-cmd-prefix",
            "unsafe",
        ] {
            assert!(!SWITCHES.iter().any(|switch| switch.contains(weak)), "{weak}");
        }
    }

    #[test]
    fn an_old_browser_is_refused() {
        let recent = [format!("Chrome/{OLDEST}.0.1.2"), format!("HeadlessChrome/{}.0.1.2", OLDEST + 1)];
        assert!(recent.iter().all(|product| is_recent(product)));
        let old = format!("Chrome/{}.9.9.9", OLDEST - 1);
        for product in [&old, "", "Chrome", "Chrome/", "Chrome/new", "999"] {
            assert!(!is_recent(product), "{product}");
        }
    }

    #[tokio::test]
    async fn only_what_earlier_runs_left_is_deleted() {
        let folder = TempDir::new().unwrap();
        let (left, own) = (folder.path().join("left/1/profile"), folder.path().join("own"));
        for path in [&left, &own] {
            fs::create_dir_all(path).await.unwrap();
        }
        clear_left(folder.path(), &own).await;
        assert!(own.exists() && !folder.path().join("left").exists());
        clear_left(&folder.path().join("missing"), &own).await;
    }
}
