//! The browser of one agent. Where the system allows it, it runs in a restricted process of its own, so a bad page has
//! to break out of two sandboxes, and finds nothing of the agent or the user there.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Weak},
    time::Duration,
};

use huxflux_hux::Answered;
use huxflux_kernel::{Error, Result};
use huxflux_live::Session;
use huxflux_protocol::ScreenState;
use huxflux_sandbox::{Back, Localhost, Rules, Tool};
use tokio::{
    sync::{Mutex, watch},
    task::JoinHandle,
    time::{Instant, sleep_until, timeout},
};

use crate::{
    pages_beside::Beside,
    pages_driven::Driven,
    pages_driver::{Driver, Programs, beside},
    pages_line::Fault,
    pages_stream::show,
    pages_text::{from_page, start_of},
    pages_user::Steps,
    pages_view,
    pages_words::{HELP, Step, understood},
};

/// For one command, which can wait 20 seconds itself.
pub(crate) const PATIENCE: Duration = Duration::from_secs(60);
/// While the user has control. `hux` itself gives up after 100 seconds.
const FOR_THE_USER: Duration = Duration::from_secs(30);
/// These do nothing on a page that the user has changed.
const ONLY_LOOK: [&str; 6] = ["errors", "look", "open", "screenshot", "size", "tabs"];
const WAS_USED: &str =
    "The user had control of the browser, so the page can be different. You have it again.";
/// What a driver says when there is nothing to say.
const DONE: &str = "Done";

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
    pub way: Way,
}

/// Where the browser runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// In a restricted process, together with the driver.
    Inside,
    /// Next to our limits, with only its own, for a Mac. There is no driver. An agent with limits has no `localhost` of
    /// its own there, so pages reach what the rules name, and the agent can't open more.
    Beside { is_limited: bool },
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
    used: Instant,
    idle: JoinHandle<()>,
    shown: Option<[JoinHandle<()>; 2]>,
    engine: Engine,
}

enum Engine {
    Inside(Box<Driven>),
    Beside(Box<Beside>),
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
        let has_own = place.way != Way::Beside { is_limited: true };
        let localhost_is = has_own.then_some(seen);
        let rules = Rules { credentials: Vec::new(), harness: Vec::new(), localhost: localhost_is, ..rules };
        Self { place, rules, localhost, open: Arc::default(), session }
    }

    /// Whether it works on this machine, or else what the user can do.
    pub async fn check(&self) -> Result<()> {
        let Place { tool, driver, programs, path, home, way, .. } = &self.place;
        if *way != Way::Inside {
            return beside(programs).await.map(drop);
        }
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
            Step::Allow(_) if self.place.way == (Way::Beside { is_limited: true }) => {
                let why = "Only the user can open a port of this computer, in this agent's access.";
                return Err(Error::conflict("browser_command", why));
            }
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
        let steps = || {
            let (open, session) = (Arc::downgrade(&self.open), Arc::clone(&self.session));
            Steps { open, driver: self.place.driver.clone(), session }
        };
        let (engine, shown) = if self.place.way == Way::Inside {
            let (driven, back) = Driven::start(&self.place, self.rules.clone()).await?;
            let shown = self.place.driver.stream.clone().zip(back);
            (Engine::Inside(driven.into()), shown.map(|(at, back)| tokio::spawn(show(steps(), back, at))))
        } else {
            let browser = beside(&self.place.programs).await?;
            let (started, taken) = Beside::start(&browser, &self.place.scratch, self.rules.clone()).await?;
            let shown = tokio::spawn(pages_view::show(steps(), started.acts.clone(), taken));
            (Engine::Beside(started.into()), Some(shown))
        };
        let shown = shown.map(|shown| [shown, tokio::spawn(steps().follow_dialogs())]);
        let (open, session) = (Arc::downgrade(&self.open), Arc::clone(&self.session));
        let idle = tokio::spawn(close_when_idle(open, session, self.place.idle));
        Ok(Open { used: Instant::now(), idle, shown, engine })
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
        let answers = match &mut self.engine {
            Engine::Inside(both) => both.run(driver, name, values).await?,
            Engine::Beside(browser) => match timeout(PATIENCE, browser.acts.run(name, values)).await {
                _ if browser.wrong().is_some() => {
                    return Err(Error::conflict("browser_ended", browser.wrong().unwrap_or_default()));
                }
                Ok(Ok(answers)) => answers,
                Ok(Err(Fault::Said(text))) => vec![Answered { code: 1, text }],
                Ok(Err(Fault::Gone)) | Err(_) => return Err(ended()),
            },
        };
        self.used = Instant::now();
        Ok(answers)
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

pub(crate) fn ended() -> Error {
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
