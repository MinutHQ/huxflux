//! Who a process belongs to, and which of them are one program to the user. Pure: the reader gives what it found.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
};

/// The system uses the number of a process again, but not together with the same start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    /// In ticks since the system started. First, so that they sort by age.
    pub started: u64,
    pub pid: u32,
}

/// Something that was started here, together with everything that it starts.
#[derive(Clone, Debug)]
pub struct Root {
    /// The value of [`MARK`](crate::MARK) that it was started with. It says who that was.
    pub mark: Arc<str>,
    pub process: Identity,
    /// How many processes there are around the actual program, such as those that hold its limits.
    pub around: usize,
    /// Whether it runs with limits that are held here. Then nothing outside of it can belong to it.
    pub limited: bool,
    pub hidden: Hidden,
}

/// What isn't a program of its own to the user.
#[derive(Clone, Debug, Default)]
pub enum Hidden {
    #[default]
    Nothing,
    /// It is still getting ready.
    Everything,
    /// The program itself, such as a shell that waits for the user.
    Program,
    /// An agent with its helpers, which ran before it got anything to do. Those that it starts later are found by
    /// how it talks with them.
    These(HashSet<Identity>),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Process {
    pub(crate) started: u64,
    pub(crate) parent: u32,
    /// Only for one that shares this program's view of processes. In another one, a mark proves nothing.
    pub(crate) mark: Option<Arc<str>>,
    pub(crate) memory: u64,
}

/// Something that a user would call one running program: a process that was started here, with all below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub top: Identity,
    pub mark: Arc<str>,
    /// Which [`Root`] it runs in now. `None` if it was cut loose, or if that has ended.
    pub root: Option<Identity>,
    pub members: Vec<Identity>,
    /// In bytes. What several processes share is left out, or it would count many times.
    pub memory: u64,
    /// By number. Each only once.
    pub ports: Vec<Port>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Port {
    pub number: u16,
    pub reach: Reach,
}

/// Who can connect. The later ones include the earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// It listens in a network of its own, with nothing else in it.
    Closed,
    ThisComputer,
    Network,
}

pub(crate) type Processes = HashMap<u32, Process>;

#[derive(Clone, Debug)]
pub(crate) struct Owner {
    pub(crate) mark: Arc<str>,
    pub(crate) root: Option<Identity>,
}

/// Only those that were started here. Who started a process is proven by the system. A mark counts only where that
/// says nothing, and never for something that has limits.
pub(crate) fn owners(all: &Processes, roots: &[Root]) -> HashMap<u32, Owner> {
    let known: HashMap<u32, &Root> = roots.iter().map(|root| (root.process.pid, root)).collect();
    let limited: HashSet<&str> = roots.iter().filter(|root| root.limited).map(|root| &*root.mark).collect();
    let mut found: HashMap<u32, Option<Owner>> = HashMap::new();
    for pid in all.keys() {
        let (mut line, mut next) = (Vec::new(), *pid);
        let owner = loop {
            if let Some(owner) = found.get(&next) {
                break owner.clone();
            }
            let Some(process) = all.get(&next) else { break None };
            if let Some(root) = known.get(&next).filter(|root| root.process.started == process.started) {
                line.push(next);
                break Some(Owner { mark: Arc::clone(&root.mark), root: Some(root.process) });
            }
            // It can't be its own ancestor, except in a list that was read while processes came and went.
            if line.contains(&next) {
                break None;
            }
            line.push(next);
            match parent(all, process) {
                Some(parent) => next = parent,
                None => break None,
            }
        };
        // From the oldest down, because the mark of an ancestor counts for all that have none.
        let mut owner = owner;
        for pid in line.into_iter().rev() {
            let mark = all.get(&pid).and_then(|process| process.mark.clone());
            let marked =
                mark.filter(|mark| !limited.contains(&**mark)).map(|mark| Owner { mark, root: None });
            owner = owner.or(marked);
            found.insert(pid, owner.clone());
        }
    }
    found.into_iter().filter_map(|(pid, owner)| Some((pid, owner?))).collect()
}

fn parent(all: &Processes, process: &Process) -> Option<u32> {
    // A younger one took the number of the real parent, which has ended.
    all.get(&process.parent).filter(|parent| parent.started <= process.started).map(|_| process.parent)
}

/// Whether the first one keeps the second one, its child, to talk with.
type TalksWith = fn(u32, Identity) -> bool;

/// The processes that aren't shown.
fn hidden(
    all: &Processes,
    owners: &HashMap<u32, Owner>,
    roots: &[Root],
    talks_with: TalksWith,
) -> HashSet<u32> {
    let (mut hidden, mut agents) = (HashSet::new(), Vec::new());
    for root in roots {
        if matches!(root.hidden, Hidden::Everything) {
            let is_in_it = |owner: &Owner| owner.root == Some(root.process);
            hidden.extend(owners.iter().filter(|(_, owner)| is_in_it(owner)).map(|(pid, _)| *pid));
        }
        let steps = root.around + usize::from(matches!(root.hidden, Hidden::Program));
        let (mut next, mut around) = (Some(root.process.pid), HashSet::new());
        for _ in 0..steps {
            let Some(pid) = next else { break };
            around.insert(pid);
            // The others were cut loose and moved there. The first one stays until all of it ends.
            let below = all.iter().filter(|(_, process)| process.parent == pid);
            next = below.min_by_key(|(pid, process)| (process.started, **pid)).map(|(pid, _)| *pid);
        }
        if let Hidden::These(these) = &root.hidden {
            let is_there = |one: &&Identity| all.get(&one.pid).is_some_and(|now| now.started == one.started);
            let these: Vec<_> = these.iter().filter(is_there).map(|one| one.pid).collect();
            // Not those around it, because what was cut loose is moved there.
            agents.extend(these.iter().copied().filter(|pid| !around.contains(pid)));
            hidden.extend(these);
        }
        hidden.extend(around);
    }
    let mut below: HashMap<u32, Vec<Identity>> = HashMap::new();
    for (pid, process) in all.iter().filter(|_| !agents.is_empty()) {
        if let Some(parent) = parent(all, process) {
            below.entry(parent).or_default().push(Identity { pid: *pid, started: process.started });
        }
    }
    while let Some(agent) = agents.pop() {
        for child in below.remove(&agent).unwrap_or_default() {
            if !hidden.contains(&child.pid) && talks_with(agent, child) {
                hidden.insert(child.pid);
                agents.push(child.pid);
            }
        }
    }
    hidden
}

/// Oldest first. `ports` says where each process listens.
pub(crate) fn programs(
    all: &Processes,
    owners: &HashMap<u32, Owner>,
    roots: &[Root],
    ports: &HashMap<u32, Vec<Port>>,
    talks_with: TalksWith,
) -> Vec<Program> {
    let hidden = hidden(all, owners, roots, talks_with);
    let is_shown = |pid: &u32| owners.contains_key(pid) && !hidden.contains(pid);
    let mut tops: HashMap<u32, Vec<u32>> = HashMap::new();
    for pid in all.keys().filter(|pid| is_shown(pid)) {
        let mut top = *pid;
        while let Some(above) = all.get(&top).and_then(|process| parent(all, process)).filter(is_shown) {
            if above == *pid {
                break;
            }
            top = above;
        }
        tops.entry(top).or_default().push(*pid);
    }
    let identity = |pid: u32| all.get(&pid).map(|process| Identity { pid, started: process.started });
    let mut found: Vec<Program> = tops
        .into_iter()
        .filter_map(|(top, pids)| {
            let owner = owners.get(&top)?;
            let mut open: BTreeMap<u16, Reach> = BTreeMap::new();
            for port in pids.iter().filter_map(|pid| ports.get(pid)).flatten() {
                let reach = open.entry(port.number).or_insert(port.reach);
                *reach = port.reach.max(*reach);
            }
            let mut members: Vec<_> = pids.iter().filter_map(|pid| identity(*pid)).collect();
            members.sort();
            Some(Program {
                top: identity(top)?,
                mark: Arc::clone(&owner.mark),
                root: owner.root,
                memory: pids.iter().filter_map(|pid| all.get(pid)).map(|process| process.memory).sum(),
                members,
                ports: open.into_iter().map(|(number, reach)| Port { number, reach }).collect(),
            })
        })
        .collect();
    found.sort_by_key(|program| program.top);
    found
}

/// Who can connect to something that listens there, in the network that this program is in too.
pub(crate) fn reach(address: IpAddr) -> Reach {
    if address.to_canonical().is_loopback() { Reach::ThisComputer } else { Reach::Network }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENT: &str = "run/wsp/agent/a";
    const OTHER: &str = "run/wsp/agent/b";

    /// From lines like `12 <- 1 mark`, where a higher number started later.
    fn all(lines: &[(u32, u32, Option<&str>)]) -> Processes {
        let process = |pid: u32, parent, mark: Option<&str>| Process {
            started: pid.into(),
            parent,
            mark: mark.map(Into::into),
            memory: 1,
        };
        lines.iter().map(|(pid, parent, mark)| (*pid, process(*pid, *parent, *mark))).collect()
    }

    fn id(pid: u32) -> Identity {
        Identity { pid, started: pid.into() }
    }

    fn root(pid: u32, mark: &str, hidden: Hidden) -> Root {
        Root { mark: mark.into(), process: id(pid), around: 0, limited: false, hidden }
    }

    fn seen(all: &Processes, roots: &[Root]) -> Vec<(u32, String, usize)> {
        let found =
            programs(all, &owners(all, roots), roots, &HashMap::new(), |_, child| child.pid % 10 == 4);
        found.into_iter().map(|one| (one.top.pid, one.mark.to_string(), one.members.len())).collect()
    }

    #[test]
    fn who_started_it_counts_more_than_what_it_says() {
        let all = all(&[
            (1, 0, None),
            (10, 1, None),
            (11, 10, Some(OTHER)),
            (12, 11, None),
            (20, 1, Some(OTHER)),
            (21, 20, None),
            (30, 1, None),
        ]);
        let found = seen(&all, &[root(10, AGENT, Hidden::Program)]);
        assert_eq!(found, [(11, AGENT.into(), 2), (20, OTHER.into(), 2)]);
    }

    #[test]
    fn nothing_outside_of_the_limits_of_an_agent_belongs_to_it() {
        let all = all(&[(1, 0, None), (10, 1, None), (11, 10, None), (20, 1, Some(AGENT))]);
        let limited = Root { limited: true, ..root(10, AGENT, Hidden::Program) };
        assert_eq!(seen(&all, &[limited]), [(11, AGENT.into(), 1)]);
    }

    #[test]
    fn what_holds_the_limits_is_hidden_and_what_was_cut_loose_in_there_is_not() {
        let all = all(&[
            (10, 1, None),
            (11, 10, None),
            (12, 11, None),
            (13, 12, None),
            (14, 13, None),
            (15, 11, None),
        ]);
        for (hidden, expected) in [(Hidden::Program, vec![14, 15]), (Hidden::Nothing, vec![13, 15])] {
            let limited = Root { around: 3, limited: true, ..root(10, AGENT, hidden) };
            let tops: Vec<_> = seen(&all, &[limited]).into_iter().map(|one| one.0).collect();
            assert_eq!(tops, expected);
        }
    }

    #[test]
    fn helpers_of_an_agent_are_hidden_only_while_they_are_the_same_process() {
        let all = all(&[(10, 1, None), (11, 10, None), (12, 11, None), (13, 11, None)]);
        let mut gone = id(13);
        gone.started = 5;
        let these = Hidden::These([id(10), id(11), id(12), gone].into());
        assert_eq!(seen(&all, &[root(10, AGENT, these)]), [(13, AGENT.into(), 1)]);
        assert_eq!(seen(&all, &[root(10, AGENT, Hidden::Everything)]), []);
    }

    /// Here, a process whose number ends in 4 talks with its parent.
    #[test]
    fn helpers_that_come_later_are_hidden_and_what_they_run_is_not() {
        let all = all(&[
            (10, 1, None),
            (11, 10, None),
            (12, 11, None),
            (14, 12, None),
            (24, 14, None),
            (25, 24, None),
            (34, 11, None),
            (35, 12, None),
            (44, 35, None),
        ]);
        let ready = Hidden::These([id(10), id(11), id(12)].into());
        let limited = Root { around: 2, limited: true, ..root(10, AGENT, ready) };
        let found = seen(&all, &[limited]);
        let expected = [(25, 1), (34, 1), (35, 2)].map(|(pid, members)| (pid, AGENT.into(), members));
        assert_eq!(found, expected, "what a helper runs, what was cut loose, and a command with its helper");
    }

    #[test]
    fn a_number_that_was_used_again_makes_nobody_related() {
        let mut all = all(&[(10, 1, None), (20, 1, None), (21, 20, None)]);
        // The real parent of 21 is gone, and a process of the agent got its number later.
        all.get_mut(&20).unwrap().started = 99;
        let mut roots = [root(20, AGENT, Hidden::Nothing)];
        roots[0].process.started = 99;
        assert_eq!(seen(&all, &roots), [(20, AGENT.into(), 1)]);
        roots[0].process.started = 7;
        assert_eq!(seen(&all, &roots), [], "the root itself is another process now");
    }

    #[test]
    fn a_list_that_was_read_while_it_changed_never_hangs() {
        let all: Processes = [(1, 2), (2, 1)]
            .map(|(pid, parent)| (pid, Process { parent, mark: Some(AGENT.into()), ..Process::default() }))
            .into();
        assert_eq!(owners(&all, &[]).len(), 2);
        seen(&all, &[]);
    }

    #[test]
    fn a_program_has_each_port_once_with_its_widest_reach() {
        let all = all(&[(10, 1, Some(AGENT)), (11, 10, None), (12, 10, None)]);
        let port = |number, reach| Port { number, reach };
        let ports = HashMap::from([
            (11, vec![port(3000, Reach::ThisComputer), port(80, Reach::Network)]),
            (12, vec![port(3000, Reach::Network), port(3000, Reach::ThisComputer)]),
        ]);
        let found = programs(&all, &owners(&all, &[]), &[], &ports, |_, _| false);
        assert_eq!(found[0].ports, [port(80, Reach::Network), port(3000, Reach::Network)]);
        assert_eq!(found[0].memory, 3);
    }

    #[test]
    fn only_loopback_addresses_stay_on_this_computer() {
        for (address, expected) in [
            ("127.0.0.1", Reach::ThisComputer),
            ("127.8.0.1", Reach::ThisComputer),
            ("::1", Reach::ThisComputer),
            ("::ffff:127.0.0.1", Reach::ThisComputer),
            ("0.0.0.0", Reach::Network),
            ("::", Reach::Network),
            ("192.168.1.5", Reach::Network),
        ] {
            assert_eq!(reach(address.parse().unwrap()), expected, "{address}");
        }
    }
}
