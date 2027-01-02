//! Who started a program, and which changes are worth telling. Pure.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    str::FromStr,
    time::{Duration, Instant},
};

use huxflux_kernel::{AgentId, TerminalId, WorkspaceId};
use huxflux_processes::Identity;
use huxflux_protocol::{OpenPort, RunningProcess, WorkspaceProcesses};

/// Agents run many short commands, and nobody needs to hear of them.
const SETTLED: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Starter {
    pub(crate) workspace: WorkspaceId,
    pub(crate) who: Who,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Who {
    Agent(AgentId),
    Terminal(TerminalId),
    /// Its script runs in this terminal.
    Setup(TerminalId),
    /// The user signs in to a harness in this terminal.
    SignIn(TerminalId),
}

impl fmt::Display for Starter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.workspace, self.who)
    }
}

/// Without the workspace, which everybody who may use it knows.
impl fmt::Display for Who {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Agent(id) => write!(formatter, "agent/{id}"),
            Self::Terminal(id) => write!(formatter, "terminal/{id}"),
            Self::Setup(id) => write!(formatter, "setup/{id}"),
            Self::SignIn(id) => write!(formatter, "sign-in/{id}"),
        }
    }
}

impl FromStr for Starter {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut parts = text.splitn(3, '/');
        let (Some(workspace), Some(kind), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(());
        };
        let who = match kind {
            "agent" => Who::Agent(id.parse().map_err(|_| ())?),
            "terminal" => Who::Terminal(id.parse().map_err(|_| ())?),
            "setup" => Who::Setup(id.parse().map_err(|_| ())?),
            "sign-in" => Who::SignIn(id.parse().map_err(|_| ())?),
            _ => return Err(()),
        };
        Ok(Self { workspace: workspace.parse().map_err(|_| ())?, who })
    }
}

/// A program that runs now.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub(crate) workspace: WorkspaceId,
    pub(crate) process: Identity,
    pub(crate) ports: Vec<OpenPort>,
    /// Its agent has done nothing since the last look. False for what nobody but the user started.
    pub(crate) is_agent_idle: bool,
}

struct Known {
    since: Instant,
    /// Since when its agent is idle, also in milliseconds for people.
    idle: Option<(Instant, i64)>,
    is_settled: bool,
}

/// What was told, so that only changes are.
pub(crate) struct News {
    /// How long something runs for an idle agent before the user should hear of it.
    patience: Duration,
    known: HashMap<Identity, Known>,
    told: HashMap<WorkspaceId, WorkspaceProcesses>,
    /// Ports that somebody saw between two looks, and that differ from what was told.
    shown: HashMap<WorkspaceId, Vec<OpenPort>>,
}

impl News {
    pub(crate) fn new(patience: Duration) -> Self {
        Self { patience, known: HashMap::new(), told: HashMap::new(), shown: HashMap::new() }
    }

    /// Whether it is more than one of many short commands.
    pub(crate) fn is_settled(&self, process: Identity) -> bool {
        self.known.get(&process).is_some_and(|known| known.is_settled)
    }

    /// Since when it runs for an idle agent, and whether that is long.
    pub(crate) fn idle_since(&self, process: Identity, now: Instant) -> Option<(i64, bool)> {
        let (since, since_ms) = self.known.get(&process)?.idle?;
        Some((since_ms, now.duration_since(since) >= self.patience))
    }

    /// Somebody looked by themselves. If that isn't what the next look finds, they hear of it, also if everybody else
    /// knows it already. `workspace` is all that they looked at, or `None` for everything.
    pub(crate) fn show(&mut self, workspace: Option<WorkspaceId>, found: &[RunningProcess]) {
        let mut all: BTreeMap<_, Vec<_>> = match workspace {
            Some(id) => BTreeMap::from([(id, Vec::new())]),
            None => self.told.keys().map(|id| (*id, Vec::new())).collect(),
        };
        for one in found {
            all.entry(one.workspace).or_default().extend(&one.ports);
        }
        for (workspace, ports) in all {
            let ports = tidy(ports);
            if self.told.get(&workspace).map_or(&[][..], |told| &told.ports) != ports {
                self.shown.insert(workspace, ports);
            }
        }
    }

    pub(crate) fn read(&mut self, seen: Vec<Seen>, now: Instant, now_ms: i64) -> Vec<WorkspaceProcesses> {
        let running: HashSet<_> = seen.iter().map(|one| one.process).collect();
        self.known.retain(|process, _| running.contains(process));
        let nothing = |workspace: WorkspaceId| WorkspaceProcesses {
            workspace,
            running: 0,
            ports: Vec::new(),
            left_running: 0,
        };
        let known = self.told.keys().chain(self.shown.keys());
        let mut all: BTreeMap<_, _> = known.map(|id| (*id, nothing(*id))).collect();
        for Seen { workspace, process, ports, is_agent_idle } in seen {
            let known =
                self.known.entry(process).or_insert(Known { since: now, idle: None, is_settled: false });
            known.idle = is_agent_idle.then(|| known.idle.unwrap_or((now, now_ms)));
            // A server counts at once.
            known.is_settled = !ports.is_empty() || now.duration_since(known.since) >= SETTLED;
            if !known.is_settled {
                continue;
            }
            let is_long = known.idle.is_some_and(|(since, _)| now.duration_since(since) >= self.patience);
            let of_it = all.entry(workspace).or_insert_with(|| nothing(workspace));
            of_it.running += 1;
            of_it.left_running += usize::from(is_long);
            of_it.ports.extend(ports);
        }
        let mut news = Vec::new();
        for (workspace, mut now) in all {
            now.ports = tidy(now.ports);
            let before = if now.running == 0 {
                self.told.remove(&workspace)
            } else {
                self.told.insert(workspace, now.clone())
            };
            let was_shown = self.shown.remove(&workspace).is_some_and(|ports| ports != now.ports);
            if was_shown || before.unwrap_or_else(|| nothing(workspace)) != now {
                news.push(now);
            }
        }
        news
    }
}

fn tidy(mut ports: Vec<OpenPort>) -> Vec<OpenPort> {
    ports.sort();
    ports.dedup();
    ports
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::{PortReach, StartedBy};

    use super::*;

    #[test]
    fn a_starter_is_read_as_it_was_written() {
        let workspace = WorkspaceId::generate();
        for who in [
            Who::Agent(AgentId::generate()),
            Who::Terminal(TerminalId::generate()),
            Who::Setup(TerminalId::generate()),
            Who::SignIn(TerminalId::generate()),
        ] {
            let starter = Starter { workspace, who };
            assert_eq!(starter.to_string().parse(), Ok(starter));
        }
        let agent = AgentId::generate();
        for bad in [
            "",
            "x",
            &format!("{workspace}/agent"),
            &format!("{workspace}/root/{agent}"),
            &format!("{agent}/agent/{agent}"),
            &format!("{workspace}/agent/{agent}/x"),
        ] {
            assert!(bad.parse::<Starter>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_server_is_told_at_once_and_a_short_command_never() {
        let (mut news, start) = (News::new(Duration::MAX), Instant::now());
        let workspace = WorkspaceId::generate();
        let port = |port| OpenPort { port, reach: PortReach::ThisComputer };
        let one = |pid: u32, ports: &[u16]| Seen {
            workspace,
            process: Identity { started: 1, pid },
            ports: ports.iter().map(|number| port(*number)).collect(),
            is_agent_idle: true,
        };
        let mut told = |seen: &[Seen], seconds: u64| {
            let all = news.read(seen.to_vec(), start + Duration::from_secs(seconds), 0);
            all.into_iter().map(|one| (one.running, one.ports.len())).collect::<Vec<_>>()
        };
        assert_eq!(told(&[one(1, &[])], 0), []);
        assert_eq!(told(&[], 1), [], "nobody heard of it");
        assert_eq!(told(&[one(2, &[80])], 2), [(1, 1)]);
        assert_eq!(told(&[one(2, &[80]), one(3, &[])], 3), []);
        assert_eq!(told(&[one(2, &[80]), one(3, &[])], 8), [(2, 1)]);
        assert_eq!(told(&[one(3, &[]), one(2, &[80])], 9), [], "nothing new");
        assert_eq!(told(&[one(2, &[81, 80]), one(3, &[80])], 10), [(2, 2)]);
        assert_eq!(told(&[], 11), [(0, 0)]);
        assert_eq!(told(&[], 12), []);
    }

    #[test]
    fn whoever_looked_between_two_looks_hears_what_changed_since() {
        let (mut news, start) = (News::new(Duration::MAX), Instant::now());
        let workspace = WorkspaceId::generate();
        let port = OpenPort { port: 80, reach: PortReach::ThisComputer };
        let server = |pid: u32| Seen {
            workspace,
            process: Identity { started: 1, pid },
            ports: vec![port],
            is_agent_idle: true,
        };
        let listed = RunningProcess {
            id: "2".into(),
            workspace,
            started_by: StartedBy::Agent,
            terminal: None,
            name: "server".into(),
            command: String::new(),
            started_at_ms: 0,
            memory: 0,
            processes: 1,
            ports: vec![port],
            agent_idle_since_ms: None,
            left_running: false,
        };
        let told = |news: &mut News, seen: &[Seen]| {
            news.read(seen.to_vec(), start, 0).into_iter().map(|one| one.ports.len()).collect::<Vec<_>>()
        };
        assert_eq!(told(&mut news, &[server(1)]), [1]);
        assert_eq!(told(&mut news, &[]), [0]);
        for wanted in [Some(workspace), None] {
            news.show(wanted, std::slice::from_ref(&listed));
            assert_eq!(told(&mut news, &[]), [0], "the next server came and went in between");
            assert_eq!(told(&mut news, &[]), [0_usize; 0], "once is enough");
        }
        assert_eq!(told(&mut news, &[server(3)]), [1]);
        for wanted in [Some(workspace), None] {
            news.show(wanted, &[]);
            assert_eq!(told(&mut news, &[server(4)]), [1], "it was swapped when somebody looked");
            news.show(wanted, std::slice::from_ref(&listed));
            assert_eq!(told(&mut news, &[server(4)]), [0_usize; 0], "they saw the same");
        }
    }

    #[test]
    fn what_runs_for_an_hour_after_its_agent_became_idle_is_told_once() {
        const HOUR: u64 = 3600;
        let (mut news, start) = (News::new(Duration::from_secs(HOUR)), Instant::now());
        let (workspace, process) = (WorkspaceId::generate(), Identity { started: 1, pid: 1 });
        let mut look = |is_agent_idle: bool, seconds: u64| {
            let now = start + Duration::from_secs(seconds);
            let seen = Seen { workspace, process, ports: Vec::new(), is_agent_idle };
            let told = news.read(vec![seen], now, i64::try_from(seconds).unwrap() * 1000);
            let told: Vec<_> = told.into_iter().map(|one| (one.running, one.left_running)).collect();
            (told, news.idle_since(process, now))
        };
        assert_eq!(look(false, 0), (vec![], None));
        assert_eq!(look(false, 2 * HOUR), (vec![(1, 0)], None), "its agent works, however long");
        let since = 2 * HOUR + 10;
        let since_ms = i64::try_from(since).unwrap() * 1000;
        assert_eq!(look(true, since), (vec![], Some((since_ms, false))));
        assert_eq!(look(true, since + HOUR - 1), (vec![], Some((since_ms, false))));
        assert_eq!(look(true, since + HOUR), (vec![(1, 1)], Some((since_ms, true))));
        assert_eq!(look(true, since + 9 * HOUR), (vec![], Some((since_ms, true))), "only once");
        assert_eq!(look(false, since + 10 * HOUR), (vec![(1, 0)], None), "the agent works again");
        assert_eq!(look(true, since + 11 * HOUR).0, [], "and the hour starts again");
        assert_eq!(look(true, since + 12 * HOUR).0, [(1, 1)]);
    }
}
