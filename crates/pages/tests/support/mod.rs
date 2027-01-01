//! A site on this machine, and a browser that looks at it.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_hux::{INSIDE, run_inside};
use huxflux_kernel::{ClientId, WorkspaceId};
use huxflux_live::Screens;
use huxflux_pages::{Driver, Pages, Part, Place, Programs, Way};
use huxflux_protocol::{Network, Screen, ScreenInput, ScreenPlace, UseScreen, WatchScreen};
use huxflux_sandbox::{Rules, Tool};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::Command,
    time::timeout,
};

pub(crate) const SOON: Duration = Duration::from_secs(20);

#[expect(clippy::disallowed_methods, reason = "this is `hux` then, and not a test")]
pub(crate) fn hux_if_asked() {
    if let Ok(plan) = std::env::var(INSIDE) {
        std::process::exit(run_inside(&plan).unwrap().into());
    }
}

/// Answers with one of its pages, which can be a whole answer, or with 404, and remembers what it was asked.
pub(crate) struct Site {
    pub(crate) port: u16,
    pub(crate) heard: Arc<Mutex<Vec<String>>>,
}

impl Site {
    pub(crate) async fn new(pages: &[(&str, &str)]) -> Self {
        let pages: BTreeMap<_, _> =
            pages.iter().map(|(at, page)| ((*at).to_owned(), (*page).to_owned())).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let site = Self { port, heard: Arc::clone(&heard) };
        let pages = Arc::new(pages);
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (pages, heard) = (Arc::clone(&pages), Arc::clone(&heard));
                tokio::spawn(async move {
                    let mut request = vec![0; 8192];
                    let length = stream.read(&mut request).await.unwrap_or_default();
                    let request = String::from_utf8_lossy(&request[..length]).into_owned();
                    let at = request.split(' ').nth(1).unwrap_or_default().to_owned();
                    heard.lock().unwrap().push(at.clone());
                    let (status, page) =
                        pages.get(&at).map_or(("404 Not Found", ""), |page| ("200 OK", page.as_str()));
                    let answer = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                         Access-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                    let answer = if page.starts_with("HTTP/") { page.into() } else { answer };
                    stream.write_all(answer.as_bytes()).await.ok();
                });
            }
        });
        site
    }

    pub(crate) fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }
}

pub(crate) struct World {
    pub(crate) pages: Pages,
    pub(crate) screens: Screens,
    pub(crate) place: ScreenPlace,
    pub(crate) home: TempDir,
}

/// Where this computer has its programs.
fn path() -> (Vec<PathBuf>, PathBuf) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    (std::env::split_paths(&path).collect(), std::env::var_os("HOME").unwrap_or_default().into())
}

/// Next to our limits, only places for a Mac are known. So this looks for one on Linux.
pub(crate) fn browser(way: Way) -> Option<PathBuf> {
    let names = ["google-chrome-stable", "google-chrome", "chromium"];
    let known = || path().0.into_iter().flat_map(|folder| names.map(|name| folder.join(name)));
    let is_needed = way != Way::Inside && cfg!(target_os = "linux");
    is_needed.then(|| known().find(|path| path.exists())).flatten()
}

impl World {
    pub(crate) async fn new(way: Way) -> Self {
        Self::with(way, Duration::from_mins(1), None).await
    }

    pub(crate) async fn with(way: Way, idle: Duration, hub: Option<u16>) -> Self {
        let hub = hub.map(|port| ("127.0.0.1".into(), port));
        let rules = Rules { network: Network::Everything, hub, ..Rules::default() };
        Self::of(way, idle, rules, browser(way)).await
    }

    pub(crate) async fn of(way: Way, idle: Duration, rules: Rules, browser: Option<PathBuf>) -> Self {
        let home = TempDir::new().unwrap();
        let (path, users) = path();
        let helper_arguments = ["inside", "--exact", "--nocapture"].map(Into::into).into();
        let helper = std::env::current_exe().unwrap();
        let place = Place {
            tool: Tool { program: "/usr/bin/bwrap".into(), helper, helper_arguments, certificates: None },
            driver: Driver::built_in().unwrap(),
            programs: Programs { driver: None, browser },
            path,
            home: users,
            scratch: home.path().join("scratch"),
            idle,
            way,
        };
        let screens = Screens::default();
        let at = ScreenPlace { workspace: WorkspaceId::generate(), client: ClientId::generate() };
        let session = screens.open(at.workspace, "Not yet.");
        let pages = Pages::new(place, rules, session);
        if let Err(why) = pages.check().await {
            panic!("Browsers can't be tested here, which is not a pass. {why}");
        }
        Self { pages, screens, place: at, home }
    }

    /// Where its profile is, as its command line names it.
    pub(crate) fn scratch(&self) -> String {
        self.home.path().canonicalize().unwrap().join("scratch").display().to_string()
    }

    pub(crate) async fn parts(&self, line: &str) -> Result<Vec<Part>, String> {
        // A value in quotes is one word.
        let words: Vec<_> = line
            .split('"')
            .enumerate()
            .flat_map(|(at, text)| {
                if at % 2 == 1 {
                    vec![text.to_owned()]
                } else {
                    text.split_whitespace().map(ToOwned::to_owned).collect()
                }
            })
            .collect();
        self.pages.call(&words).await.map_err(|error| error.to_string())
    }

    pub(crate) async fn say(&self, line: &str) -> String {
        match self.parts(line).await {
            Ok(parts) => match parts.as_slice() {
                [Part::Text(text)] => text.clone(),
                other => panic!("{line}: {other:?}"),
            },
            Err(why) => panic!("{line}: {why}"),
        }
    }

    /// What `look` calls the thing with this name.
    pub(crate) async fn number(&self, name: &str) -> String {
        let page = self.say("look").await;
        let line = page.lines().find(|line| line.contains("ref=") && line.contains(&format!("\"{name}\"")));
        let line = line.unwrap_or_else(|| panic!("{name} in {page}"));
        line.split("ref=").nth(1).unwrap().split([']', ',']).next().unwrap().to_owned()
    }
}

impl World {
    pub(crate) async fn watch(&self, after: Option<u64>) -> Screen {
        let asked = WatchScreen { place: self.place, after, wait_ms: 5000 };
        self.screens.watch(asked).await.unwrap()
    }

    /// The first that fits, while it watches as an app would.
    pub(crate) async fn watch_until(&self, fits: impl Fn(&Screen) -> bool) -> Screen {
        let looking = async {
            let mut seen = self.watch(None).await;
            while !fits(&seen) {
                seen = self.watch(Some(seen.number)).await;
            }
            seen
        };
        timeout(SOON, looking).await.unwrap()
    }

    pub(crate) async fn send(&self, inputs: Value) -> Result<(), &'static str> {
        let inputs: Vec<ScreenInput> = serde_json::from_value(inputs).unwrap();
        self.screens.send(UseScreen { place: self.place, inputs }).await.map_err(|error| error.code())
    }

    pub(crate) async fn click(&self, y: u32) {
        let at = json!({ "x": 100, "y": y });
        let with = |kind: &str| json!({ "type": kind, "x": at["x"], "y": at["y"] });
        self.send(json!([with("move"), with("press"), with("release")])).await.unwrap();
    }
}

/// How many processes there are with this in their command line.
pub(crate) async fn running(what: &str) -> usize {
    let all = Command::new("ps").args(["-A", "-ww", "-o", "args="]).output().await.unwrap();
    String::from_utf8_lossy(&all.stdout).lines().filter(|line| line.contains(what)).count()
}
