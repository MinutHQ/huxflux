//! The browser of one agent. It runs in a restricted process of its own, so a bad page has to break out of the
//! browser's sandbox and of ours, and finds nothing of the agent or the user there.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Weak},
    time::Duration,
};

use huxflux_hux::{Answered, Asked};
use huxflux_kernel::{Error, Result};
use huxflux_live::Session;
use huxflux_protocol::ScreenState;
use huxflux_sandbox::{Back, Localhost, PROXY_PORT, Places, Ready, Restricted, Rules, Tool};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Mutex, watch},
    task::JoinHandle,
    time::{Instant, sleep_until, timeout},
};

use crate::{
    pages_driver::{Driver, Found, Programs},
    pages_stream::show,
    pages_text::{from_page, start_of},
    pages_user::Steps,
    pages_words::{HELP, Step, understood},
};

/// For one command, which can wait 20 seconds itself.
const PATIENCE: Duration = Duration::from_secs(60);
/// While the user has control. `hux` itself gives up after 100 seconds.
const FOR_THE_USER: Duration = Duration::from_secs(30);
/// These do nothing on a page that the user has changed.
const ONLY_LOOK: [&str; 6] = ["errors", "look", "open", "screenshot", "size", "tabs"];
const WAS_USED: &str =
    "The user had control of the browser, so the page can be different. You have it again.";
/// A picture of a large screen fits.
const LONGEST_ANSWER: u64 = 24 * 1024 * 1024;
/// What a driver says when there is nothing to say.
const DONE: &str = "Done";
/// The brackets keep it from finding itself.
const WITHOUT_SANDBOX: &str =
    "cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' '\\n' | grep -c -e '^--no-sandbo[x]'";

/// What a browser needs to run on this machine.
#[derive(Clone, Debug)]
pub struct Place {
    pub tool: Tool,
    pub driver: Driver,
    pub programs: Programs,
    pub path: Vec<PathBuf>,
    pub home: PathBuf,
    pub scratch: PathBuf,
    /// It is closed after this long without a command.
    pub idle: Duration,
}

/// A part of an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// A PNG, in base64.
    Picture(String),
    /// A PNG that the user should be able to see later, with its title.
    Shown {
        title: String,
        picture: String,
    },
}

/// Starts the browser at the first command. It ends when this is dropped.
pub struct Pages {
    place: Place,
    rules: Rules,
    localhost: watch::Sender<Localhost>,
    open: Arc<Mutex<Option<Open>>>,
    session: Arc<Session>,
}

impl Drop for Pages {
    fn drop(&mut self) {
        self.session.stops(ScreenState::Stopped, "The agent's program ended, and its browser with it.");
    }
}

pub(crate) struct Open {
    found: Found,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    used: Instant,
    idle: JoinHandle<()>,
    shown: Option<[JoinHandle<()>; 2]>,
    // The order matters: the process ends before its connections and folders do.
    _child: Child,
    _keep: Ready,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.idle.abort();
        for task in self.shown.iter().flatten() {
            task.abort();
        }
    }
}

impl Pages {
    /// `rules` are those of the agent, without its credentials: a page may not use them. Until `lead_to`, `localhost`
    /// is this computer, with the ports that the agent names. `session` is what the user sees of it.
    pub fn new(place: Place, rules: Rules, session: Arc<Session>) -> Self {
        let (localhost, seen) = watch::channel(Localhost::Here(BTreeSet::new()));
        let rules = Rules { credentials: Vec::new(), harness: Vec::new(), localhost: Some(seen), ..rules };
        Self { place, rules, localhost, open: Arc::default(), session }
    }

    /// Whether it works on this machine, or else what the user can do.
    pub async fn check(&self) -> Result<()> {
        let Place { tool, driver, programs, path, home, .. } = &self.place;
        let problem = |why| Error::conflict("browser_unavailable", why);
        tool.check_for_browsers().await.map_err(problem)?;
        driver.find(programs, path, home).await.map(drop)
    }

    /// From now on, `localhost` is what runs in there.
    pub fn lead_to(&self, back: Back) {
        self.localhost.send_replace(Localhost::Of(back));
    }

    pub async fn call(&self, words: &[String]) -> Result<Vec<Part>> {
        let text = |text: &str| Ok(vec![Part::Text(text.into())]);
        let (name, values, part, own) = match understood(words)? {
            Step::Help => return text(HELP),
            Step::Allow(port) => {
                self.allow(port);
                return text("Pages can reach it now. Reload to try again.");
            }
            Step::Run { name, values, part, own } => (name, values, part, own),
        };
        // Before anything else, and until the end: the user can't act meanwhile.
        let turn = self.session.agents_turn(FOR_THE_USER).await?;
        if turn.was_used && !ONLY_LOOK.contains(&name) {
            let text = format!("{WAS_USED} This was not done. Run `hux browser look` first.");
            return Err(Error::conflict("browser_was_used", text));
        }
        if let Some(own) = own {
            self.allow(own);
        }
        let mut open = self.open.lock().await;
        if open.is_none() {
            if name != "open" {
                let text = "No page is open. Start with `hux browser open <address>`.";
                return Err(Error::conflict("no_page", text));
            }
            self.session.starts();
            let started = self.start().await;
            *open = Some(started.inspect_err(|why| self.session.stops(ScreenState::Failed, why.message()))?);
            self.session.runs();
        }
        self.session.agent_did(shown(name, &values));
        let command = if name == "show" { "screenshot" } else { name };
        let answers = act(&mut open, &self.place.driver, &self.session, command, &values).await?;
        drop(open);
        let mut parts = answered(command, part, &answers)?;
        if name == "show" {
            parts = self.kept(parts, values)?;
        }
        if turn.was_used {
            parts.insert(0, Part::Text(WAS_USED.into()));
        }
        Ok(parts)
    }

    /// What a user in control sees is never kept, not even if they took it while the picture was taken.
    fn kept(&self, parts: Vec<Part>, values: Vec<String>) -> Result<Vec<Part>> {
        if self.session.is_held() {
            let text = "The user is using the browser now, so nothing was kept. Try again later.";
            return Err(Error::conflict("used_by_user", text));
        }
        let titled = parts.into_iter().zip(values).map(|(part, title)| match part {
            Part::Picture(picture) => Part::Shown { title, picture },
            other => other,
        });
        Ok(titled.collect())
    }

    fn allow(&self, port: u16) {
        self.localhost.send_if_modified(|localhost| match localhost {
            Localhost::Here(ports) => ports.insert(port),
            _ => false,
        });
    }

    async fn start(&self) -> Result<Open> {
        self.check().await?;
        let Place { tool, driver, programs, path, home, scratch, idle } = &self.place;
        let found = driver.find(programs, path, home).await?;
        let folder = |program: &PathBuf| program.parent().map(Into::into);
        let read = [Some(found.driver.clone()), folder(&found.browser)].into_iter().flatten().collect();
        let mut environment = driver.environment(&found, &format!("http://127.0.0.1:{PROXY_PORT}"));
        environment.insert("PATH".into(), "/usr/bin:/bin".into());
        let keep = tool.prepare(Restricted {
            home: home.clone(),
            scratch: scratch.clone(),
            folder: "/tmp".into(),
            program: String::new(),
            arguments: Vec::new(),
            environment,
            places: Places { read, ..Places::default() },
            sockets: Vec::new(),
            rules: self.rules.clone(),
            tools: None,
            terminal: false,
            back: driver.stream.is_some(),
            makes_sandboxes: true,
        });
        let mut keep = keep.await?;
        let mut child = Command::new(&keep.program)
            .args(&keep.arguments)
            .env_clear()
            .envs(&keep.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(ended());
        };
        let idle =
            tokio::spawn(close_when_idle(Arc::downgrade(&self.open), Arc::clone(&self.session), *idle));
        let shown = driver.stream.clone().zip(keep.back.take());
        let steps = || {
            let (open, session) = (Arc::downgrade(&self.open), Arc::clone(&self.session));
            Steps { open, driver: driver.clone(), session }
        };
        let shown = shown.map(|(at, back)| {
            [tokio::spawn(show(steps(), back, at)), tokio::spawn(steps().follow_dialogs())]
        });
        let output = BufReader::new(output);
        Ok(Open { found, input, output, used: Instant::now(), idle, shown, _child: child, _keep: keep })
    }
}

pub(crate) async fn act(
    open: &mut Option<Open>,
    driver: &Driver,
    session: &Session,
    name: &str,
    values: &[String],
) -> Result<Vec<Answered>> {
    let answers = open.as_mut().ok_or_else(ended)?.run(driver, name, values).await;
    // It can't be used any more if it didn't answer. A command that failed is an answer.
    if let Err(error) = &answers {
        session.stops(ScreenState::Failed, error.message());
        *open = None;
    }
    answers
}

async fn close_when_idle(open: Weak<Mutex<Option<Open>>>, session: Arc<Session>, idle: Duration) {
    let mut until = Instant::now() + idle;
    loop {
        sleep_until(until).await;
        let Some(open) = open.upgrade() else { return };
        let mut open = open.lock().await;
        match open.as_ref().map(|open| session.last_held().max(Some(open.used)).unwrap_or(open.used) + idle) {
            Some(later) if later > Instant::now() => until = later,
            _ => {
                let why = "It was closed because nobody used it. It opens again with the agent's next page.";
                session.stops(ScreenState::Stopped, why);
                *open = None;
                return;
            }
        }
    }
}

impl Open {
    async fn run(&mut self, driver: &Driver, name: &str, values: &[String]) -> Result<Vec<Answered>> {
        let mut answers = Vec::new();
        for command in driver.commands(name, values, &self.found.driver)? {
            let answered = self.ask(command).await?;
            let has_failed = answered.code != 0;
            answers.push(answered);
            if has_failed {
                break;
            }
        }
        if name == "open" {
            self.check_sandbox().await?;
        }
        self.used = Instant::now();
        Ok(answers)
    }

    /// Drivers leave the browser's own sandbox out in some places, such as in containers.
    async fn check_sandbox(&mut self) -> Result<()> {
        let command = ["sh", "-c", WITHOUT_SANDBOX].map(Into::into).into();
        let found = self.ask(command).await?;
        if found.text.trim() == "0" {
            return Ok(());
        }
        let text = "The browser started without its own sandbox, so it was closed.";
        Err(Error::conflict("browser_unavailable", text))
    }

    async fn ask(&mut self, command: Vec<String>) -> Result<Answered> {
        let line = serde_json::to_string(&Asked { command })? + "\n";
        let answering = async {
            self.input.write_all(line.as_bytes()).await?;
            loop {
                let mut line = Vec::new();
                let read = (&mut self.output).take(LONGEST_ANSWER).read_until(b'\n', &mut line).await?;
                if read == 0 || !line.ends_with(b"\n") {
                    return Err(ended());
                }
                if let Ok(answered) = serde_json::from_slice(&line) {
                    return Ok(answered);
                }
            }
        };
        timeout(PATIENCE, answering).await.map_err(|_| ended())?
    }
}

/// What the user sees of a command. What the agent typed is left out, because it can be a password.
fn shown(name: &str, values: &[String]) -> String {
    match (name, values) {
        ("click" | "type" | "choose", [at, ..]) => format!("{name} e{at}"),
        ("press" | "tab", [what]) => format!("{name} {what}"),
        _ => name.into(),
    }
}

fn ended() -> Error {
    Error::conflict("browser_ended", "The browser didn't answer and was closed. Open the page again.")
}

fn answered(name: &str, part: usize, answers: &[Answered]) -> Result<Vec<Part>> {
    let text: Vec<_> = answers.iter().map(|answered| answered.text.trim()).collect();
    if let Some(failed) = answers.last().filter(|answered| answered.code != 0) {
        return Err(Error::conflict("browser_command", from_page(&failed.text, 0)));
    }
    Ok(vec![match (name, answers) {
        ("screenshot", [_, picture]) => Part::Picture(picture.text.trim().into()),
        ("look", _) => Part::Text(from_page(&text.concat(), part)),
        // The last ones only clear what was shown.
        ("errors", [first, second, third, ..]) => {
            let all = [first, second, third].map(|answered| answered.text.trim());
            let all: Vec<_> = all.into_iter().filter(|text| !text.is_empty()).collect();
            Part::Text(from_page(&start_of(&all.join("\n")), 0))
        }
        // Everything longer can have something of the page in it, such as its title.
        _ if text.concat().ends_with(DONE) => Part::Text(DONE.into()),
        _ => Part::Text(from_page(&start_of(&text.concat()), 0)),
    }])
}
