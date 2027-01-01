//! The restricted process: a program that sees only what it is given, together with everything it starts.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
};

use huxflux_hux::{INSIDE, Inside};
use huxflux_kernel::{Error, Result};
use tempfile::TempDir;
use tokio::{fs, process::Command};

use huxflux_protocol::NO_SECRET;

use crate::{
    sandbox_back::{Back, way_back},
    sandbox_credentials::Opener,
    sandbox_door::{Address, Door},
    sandbox_keeper::{Held, hold},
    sandbox_linux::{self, LIMITS, NEW_SESSION, explained},
    sandbox_mac::{self, DeveloperTools},
    sandbox_places::{Mount, OnMac, Places, mounts},
    sandbox_proxy::Proxy,
    sandbox_rules::Rules,
    sandbox_tools::ToolsAddress,
};
#[cfg(target_os = "linux")]
use crate::{
    sandbox_guard::Guard,
    sandbox_places::{give_locks, held},
};

/// The proxy inside. Unusual ones, so that they don't get in the way of what an agent starts.
pub const PROXY_PORT: u16 = 47128;
pub const TOOLS_PORT: u16 = 47129;

/// Variables in which programs look for the certificates to trust. There is no name that all of them know.
const TRUSTED: &str = include_str!("trusted.json");

/// What to run, and what it may reach.
#[derive(Clone, Debug)]
pub struct Restricted {
    /// The user's home folder. The program finds an empty one there.
    pub home: PathBuf,
    /// Where to put what is made for this program only. It is deleted when the program has ended.
    pub scratch: PathBuf,
    pub folder: PathBuf,
    pub program: String,
    pub arguments: Vec<String>,
    /// All of it. Nothing of Huxflux's own environment is passed on, because that can hold passwords.
    pub environment: BTreeMap<String, String>,
    pub places: Places,
    /// Sockets outside that it may use.
    pub sockets: Vec<PathBuf>,
    pub rules: Rules,
    pub tools: Option<ToolsAddress>,
    /// It gets a terminal that was made for it alone.
    pub terminal: bool,
    /// Whether someone outside can reach the ports in there. Only on Linux.
    pub back: bool,
    /// For a browser, which makes a sandbox for each page and doesn't start safely without. It gives the program more
    /// of the system to attack, so never do this for an agent. Only on Linux.
    pub makes_sandboxes: bool,
}

/// What makes programs restricted on this machine.
#[derive(Clone, Debug)]
pub struct Tool {
    /// `bwrap`, or what macOS has for this.
    pub program: PathBuf,
    /// `hux`, which connects the program with what is outside, and on a Mac ends what it leaves running.
    pub helper: PathBuf,
    pub helper_arguments: Vec<String>,
    /// Certificates to trust where a credential is added, instead of those of the system.
    pub certificates: Option<PathBuf>,
}

/// Ready to start. Keep it until the program has ended, or it loses its connections.
pub struct Ready {
    pub program: String,
    pub arguments: Vec<String>,
    /// Must be the only environment.
    pub environment: BTreeMap<String, String>,
    /// Where the hub's tools are for this program.
    pub tools_url: Option<String>,
    pub back: Option<Back>,
    replaced: Arc<Mutex<Option<PathBuf>>>,
    #[cfg(target_os = "linux")]
    _guard: Guard,
    /// On a Mac, everything inside ends with it.
    _held: Option<Held>,
    _doors: Vec<Door>,
    _own: TempDir,
}

impl Ready {
    /// What someone outside replaced, so that the program had to end.
    pub fn replaced(&self) -> Option<PathBuf> {
        self.replaced.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Tool {
    /// Whether it works on this machine. If not, says what the user can do.
    pub async fn check(&self) -> std::result::Result<(), String> {
        let mut command = Command::new(&self.program);
        if cfg!(target_os = "macos") {
            command.args(["-p", "(version 1)(allow default)", "/usr/bin/true"]);
        } else {
            command.args(LIMITS).args(["--ro-bind", "/", "/", "--proc", "/proc", "true"]);
        }
        match command.stdin(Stdio::null()).kill_on_drop(true).output().await {
            Ok(output) if output.status.success() => Ok(()),
            Ok(output) => Err(explained(&String::from_utf8_lossy(&output.stderr))),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(missing().into()),
            Err(error) => Err(format!("{} can't be started: {error}", self.program.display())),
        }
    }

    /// Whether a program can also make sandboxes in there, as browsers do.
    pub async fn check_for_browsers(&self) -> std::result::Result<(), String> {
        if cfg!(target_os = "macos") {
            return Err(NOT_ON_MAC.into());
        }
        self.check().await?;
        let mut limits = LIMITS.map(ToOwned::to_owned).to_vec();
        limits.extend(["--ro-bind", "/", "/", "--proc", "/proc", "--"].map(ToOwned::to_owned));
        sandbox_linux::let_make_sandboxes(&mut limits);
        let mut command = Command::new(&self.program);
        command.args(limits).arg(&self.program);
        command.args(["--unshare-user", "--unshare-pid", "--unshare-net", "--ro-bind", "/", "/", "true"]);
        let output = command.stdin(Stdio::null()).kill_on_drop(true).output().await;
        match output {
            Ok(output) if output.status.success() => Ok(()),
            _ => Err(sandbox_linux::NO_BROWSERS.into()),
        }
    }

    pub async fn prepare(&self, restricted: Restricted) -> Result<Ready> {
        if cfg!(target_os = "macos") {
            self.on_mac(restricted).await
        } else if restricted.places.on_mac != OnMac::default() {
            Err(Error::conflict("limits_unavailable", "These limits work only on a Mac."))
        } else {
            self.on_linux(restricted).await
        }
    }

    async fn on_linux(&self, mut restricted: Restricted) -> Result<Ready> {
        let own = own_folder(&restricted.scratch).await?;
        let sockets = own.path().join("sockets");
        let mut places = restricted.places;
        let (proxy, trusted) = self.proxy(restricted.rules, own.path(), &mut places).await?;
        let mut doors = vec![Door::in_folder(&sockets, Arc::new(proxy))?];
        let mut tools_url = None;
        if let Some(tools) = restricted.tools {
            tools_url = Some(tools.seen_at(TOOLS_PORT));
            doors.push(Door::in_folder(&sockets, Arc::new(tools))?);
        }
        places.read.append(&mut restricted.sockets);
        places.read.push(self.helper.clone());
        let mut open = Vec::new();
        for (door, port) in doors.iter().zip([PROXY_PORT, TOOLS_PORT]) {
            if let Address::Socket(path) = &door.at {
                places.read.push(path.to_path_buf());
                open.push((port, path.to_string_lossy().into_owned()));
            }
        }
        let mut inside = Inside { doors: open, ..Inside::default() };
        let mut back = None;
        if restricted.back {
            let (entrance, way) = way_back();
            let door = Door::in_folder(&sockets, Arc::new(entrance))?;
            if let Address::Socket(path) = &door.at {
                places.read.push(path.to_path_buf());
                inside.back = Some(path.to_string_lossy().into_owned());
            }
            doors.push(door);
            back = Some(way);
        }
        let temporary = PathBuf::from("/tmp");
        let own_folders = vec![
            (restricted.home.clone(), own.path().join("home")),
            (temporary.clone(), own.path().join("tmp")),
        ];
        #[cfg_attr(not(target_os = "linux"), expect(unused_mut, reason = "locks change it"))]
        let mut mounts = mounts(&places, own_folders).await?;
        #[cfg(target_os = "linux")]
        let copies = give_locks(&places.locked, &mut mounts, own.path()).await?;
        for (at, to) in &places.links {
            link(&own.path().join("home"), &restricted.home, at, to).await?;
        }
        let replaced = Arc::default();
        #[cfg(target_os = "linux")]
        let guard =
            Guard::over(held(&places, &mounts), copies, own.path().into(), Arc::clone(&replaced)).await?;
        let system = sandbox_linux::system().await;
        let mut arguments = sandbox_linux::arguments(&system, &mounts, &restricted.folder);
        if restricted.makes_sandboxes {
            sandbox_linux::let_make_sandboxes(&mut arguments);
        }
        if restricted.terminal {
            // It would take the terminal away. Nobody else uses that one, so there is nothing to protect.
            arguments.retain(|argument| argument != NEW_SESSION);
        }
        arguments.push(self.helper.to_string_lossy().into_owned());
        arguments.extend(self.helper_arguments.iter().cloned());
        if !restricted.program.is_empty() {
            inside.command = [vec![restricted.program], restricted.arguments].concat();
        }
        let mut environment = trusted;
        environment.extend(surroundings(&restricted.home, &temporary, PROXY_PORT));
        environment.extend(restricted.environment);
        environment.insert(INSIDE.into(), inside.as_text()?);
        let program = self.program.to_string_lossy().into_owned();
        Ok(Ready {
            program,
            arguments,
            environment,
            tools_url,
            back,
            replaced,
            #[cfg(target_os = "linux")]
            _guard: guard,
            _held: None,
            _doors: doors,
            _own: own,
        })
    }

    async fn on_mac(&self, restricted: Restricted) -> Result<Ready> {
        if restricted.makes_sandboxes {
            return Err(Error::conflict("limits_unavailable", NOT_ON_MAC));
        }
        let own = own_folder(&restricted.scratch).await?;
        let mut places = restricted.places;
        let (proxy, trusted) = self.proxy(restricted.rules, own.path(), &mut places).await?;
        let mut doors = vec![Door::at_a_port(Arc::new(proxy)).await?];
        let mut tools_url = None;
        if let Some(tools) = restricted.tools {
            let url = tools.clone();
            let door = Door::at_a_port(Arc::new(tools)).await?;
            tools_url = door.port().map(|port| url.seen_at(port));
            doors.push(door);
        }
        let (home, temporary) = (own.path().join("home"), own.path().join("tmp"));
        // Nothing can be put in place of something else here, so both are the real ones.
        places.read.extend(places.instead.iter().map(|instead| instead.source.clone()));
        places.instead.clear();
        // A single file can be opened there, also one that doesn't exist yet.
        places.change.extend(places.locked.drain(..).map(|locked| locked.lock));
        let pipe = own.path().join("held");
        let (held, keeper) = hold(&pipe)?;
        places.read.extend([pipe, self.helper.clone()]);
        let replaced = [&home, &temporary].map(|path| (path.clone(), path.clone())).into();
        let mounts = mounts(&places, replaced).await?;
        // The program looks in its own home for the folders of the user's that it was given.
        let is_ours = |path: &Path| path.starts_with(own.path()) || *path == self.helper;
        for path in mounts.keys().filter(|path| !is_ours(path)) {
            if !path.ancestors().skip(1).any(|folder| mounts.contains_key(folder)) {
                link(&home, &restricted.home, path, path).await?;
            }
        }
        for (at, to) in &places.links {
            link(&home, &restricted.home, at, to).await?;
        }
        let mut mounts = sandbox_mac::real(mounts).await;
        let on_mac = sandbox_mac::real_parts(places.on_mac).await;
        let tools = DeveloperTools::find().await;
        if let Some(DeveloperTools { all, .. }) = &tools {
            mounts.entry(all.clone()).or_insert_with(|| Mount::new(all.clone(), false));
        }
        let mut sockets = BTreeSet::new();
        for socket in &restricted.sockets {
            sockets.insert(sandbox_mac::real_path(socket).await);
        }
        let ports: Vec<_> = doors.iter().filter_map(Door::port).collect();
        let helper = self.helper.to_string_lossy().into_owned();
        let mut arguments =
            vec!["-p".into(), sandbox_mac::profile(&mounts, &on_mac, &sockets, &ports), helper];
        arguments.extend(self.helper_arguments.iter().cloned());
        let command = [vec![restricted.program], restricted.arguments].concat();
        let inside = Inside { keeper: Some(keeper), command, ..Inside::default() };
        let mut environment = trusted;
        environment.extend(surroundings(&home, &temporary, ports.first().copied().unwrap_or_default()));
        environment.extend(restricted.environment);
        if let Some(tools) = tools {
            tools.add_to(&mut environment);
        }
        environment.insert(INSIDE.into(), inside.as_text()?);
        let program = sandbox_mac::PROGRAM.into();
        // Never set, because there the new one is closed as well.
        let replaced = Arc::default();
        Ok(Ready {
            program,
            arguments,
            environment,
            tools_url,
            back: None,
            replaced,
            #[cfg(target_os = "linux")]
            _guard: Guard::over(Vec::new(), Vec::new(), own.path().into(), Arc::default()).await?,
            _held: Some(held),
            _doors: doors,
            _own: own,
        })
    }

    /// With what tells programs to trust it, if it adds credentials.
    async fn proxy(
        &self,
        rules: Rules,
        own: &Path,
        places: &mut Places,
    ) -> Result<(Proxy, BTreeMap<String, String>)> {
        if rules.credentials.is_empty() {
            return Ok((Proxy { rules, opener: None }, BTreeMap::new()));
        }
        // The names can't replace anything, because everything else is added after them.
        let named = rules.credentials.iter().flat_map(|credential| &credential.variables);
        let mut environment: BTreeMap<_, _> =
            named.map(|name| (name.clone(), NO_SECRET.to_owned())).collect();
        let (opener, trusted) = Opener::new(self.certificates.clone()).await?;
        let file = own.join("certificates.pem");
        fs::write(&file, trusted).await?;
        environment.extend(trusted_in()?.into_iter().map(|name| (name, file.to_string_lossy().into_owned())));
        places.read.push(file);
        Ok((Proxy { rules, opener: Some(opener) }, environment))
    }
}

pub(crate) fn trusted_in() -> Result<Vec<String>> {
    Ok(serde_json::from_str(TRUSTED)?)
}

const NOT_ON_MAC: &str = "On macOS, an agent can't have a browser of its own, because there a browser can't protect \
this computer inside of the agent's limits. You can give it a tab in your own Chrome instead.";

fn missing() -> &'static str {
    "Install bubblewrap, for example with `sudo apt install bubblewrap` or `sudo dnf install bubblewrap`."
}

async fn own_folder(scratch: &Path) -> Result<TempDir> {
    fs::create_dir_all(scratch).await?;
    // Only this user can open it.
    let own = tempfile::Builder::new().prefix("").tempdir_in(fs::canonicalize(scratch).await?)?;
    for name in ["home", "tmp", "sockets"] {
        fs::create_dir(own.path().join(name)).await?;
    }
    Ok(own)
}

/// Puts a link into the program's own home, where it would be in the user's.
async fn link(own: &Path, home: &Path, at: &Path, to: &Path) -> Result<()> {
    let Ok(rest) = at.strip_prefix(home) else { return Ok(()) };
    let link = own.join(rest);
    if let Some(folder) = link.parent() {
        fs::create_dir_all(folder).await?;
        // A folder that the user opened can be a link here, and nothing may be put into the real one.
        if !fs::canonicalize(folder).await?.starts_with(fs::canonicalize(own).await?) {
            let text = format!("{} can't be opened here as a whole, only folders in it.", at.display());
            return Err(Error::conflict("folder_refused", text));
        }
    }
    #[cfg(unix)]
    fs::symlink(to, link).await?;
    #[cfg(not(unix))]
    let _ = to;
    Ok(())
}

/// What programs look for in every environment. The proxy is known by many names.
pub(crate) fn surroundings(home: &Path, temporary: &Path, port: u16) -> BTreeMap<String, String> {
    let proxy = format!("http://127.0.0.1:{port}");
    let mut environment = BTreeMap::from([
        ("HOME".to_owned(), home.to_string_lossy().into_owned()),
        ("TMPDIR".into(), temporary.to_string_lossy().into_owned()),
        ("LANG".into(), "C.UTF-8".into()),
        ("SHELL".into(), "/bin/sh".into()),
        ("NODE_USE_ENV_PROXY".into(), "1".into()),
    ]);
    for name in ["http_proxy", "https_proxy", "all_proxy"] {
        environment.insert(name.into(), proxy.clone());
        environment.insert(name.to_uppercase(), proxy.clone());
    }
    for name in ["no_proxy", "NO_PROXY"] {
        environment.insert(name.into(), "127.0.0.1,localhost,::1".into());
    }
    environment
}
