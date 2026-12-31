//! Who started a program, and which changes are worth telling. Pure.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    str::FromStr,
    time::{Duration, Instant},
};

use huxflux_kernel::{AgentId, TerminalId, WorkspaceId};
use huxflux_processes::Identity;
use huxflux_protocol::{OpenPort, WorkspaceProcesses};

/// Agents run many short commands, and nobody needs to hear of them.
const SETTLED: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Starter {
    pub(crate) workspace: WorkspaceId,
    pub(crate) who: Who,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Agent(AgentId),
    Terminal(TerminalId),
    /// Its script runs in this terminal.
    Setup(TerminalId),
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
}

/// What was told, so that only changes are.
#[derive(Default)]
pub(crate) struct News {
    since: HashMap<Identity, Instant>,
    told: HashMap<WorkspaceId, WorkspaceProcesses>,
}

impl News {
    pub(crate) fn read(&mut self, seen: Vec<Seen>, now: Instant) -> Vec<WorkspaceProcesses> {
        self.since.retain(|process, _| seen.iter().any(|one| one.process == *process));
        let nothing =
            |workspace: WorkspaceId| WorkspaceProcesses { workspace, running: 0, ports: Vec::new() };
        let mut all: BTreeMap<_, _> = self.told.keys().map(|id| (*id, nothing(*id))).collect();
        for Seen { workspace, process, ports } in seen {
            let since = *self.since.entry(process).or_insert(now);
            // A server counts at once.
            if ports.is_empty() && now.duration_since(since) < SETTLED {
                continue;
            }
            let of_it = all.entry(workspace).or_insert_with(|| nothing(workspace));
            of_it.running += 1;
            of_it.ports.extend(ports);
        }
        let mut news = Vec::new();
        for (workspace, mut now) in all {
            now.ports.sort();
            now.ports.dedup();
            let before = if now.running == 0 {
                self.told.remove(&workspace)
            } else {
                self.told.insert(workspace, now.clone())
            };
            if before.as_ref() != Some(&now) {
                news.push(now);
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::PortReach;

    use super::*;

    #[test]
    fn a_starter_is_read_as_it_was_written() {
        let workspace = WorkspaceId::generate();
        for who in [
            Who::Agent(AgentId::generate()),
            Who::Terminal(TerminalId::generate()),
            Who::Setup(TerminalId::generate()),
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
        let (mut news, start, workspace) = (News::default(), Instant::now(), WorkspaceId::generate());
        let port = |port| OpenPort { port, reach: PortReach::ThisComputer };
        let one = |pid: u32, ports: &[u16]| Seen {
            workspace,
            process: Identity { started: 1, pid },
            ports: ports.iter().map(|number| port(*number)).collect(),
        };
        let mut told = |seen: &[Seen], seconds: u64| {
            let all = news.read(seen.to_vec(), start + Duration::from_secs(seconds));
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
}
