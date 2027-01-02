//! Who a process belongs to, and which of them are one program to the user. Pure: the reader gives what it found.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
};

/// The system uses the number of a process again, but not together with the same start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    /// As the system counts it: on Linux in ticks since it started, on a Mac in microseconds since 1970. First, so
    /// that they sort by age.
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
    /// Whether the first process that it starts only watches over its limits, as on a Mac.
    pub has_keeper: bool,
    /// Whether it runs with limits that nothing can leave. Then nothing outside of it can belong to it.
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
    /// Whom it was seen to descend from, before its parent ended.
    pub(crate) seen_with: Option<Arc<str>>,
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
    /// The system says so, and not only its mark.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "elsewhere, nothing has to be remembered")
    )]
    pub(crate) is_proven: bool,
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
                break Some(Owner {
                    mark: Arc::clone(&root.mark),
                    root: Some(root.process),
                    is_proven: true,
                });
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
            let said = |mark, is_proven| Owner { mark, root: None, is_proven };
            if let (None, Some(process)) = (&owner, all.get(&pid)) {
                let mark = process.mark.clone().filter(|mark| !limited.contains(&**mark));
                let seen = process.seen_with.clone().map(|mark| said(mark, true));
                owner = seen.or_else(|| mark.map(|mark| said(mark, false)));
            }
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
        let first_below = |pid: u32| {
            let below = all.iter().filter(|(_, process)| process.parent == pid);
            below.min_by_key(|(pid, process)| (process.started, **pid)).map(|(pid, _)| *pid)
        };
        hidden.extend(first_below(root.process.pid).filter(|_| root.has_keeper));
        let steps = root.around + usize::from(matches!(root.hidden, Hidden::Program));
        let (mut next, mut around) = (Some(root.process.pid), HashSet::new());
        for _ in 0..steps {
            let Some(pid) = next else { break };
            around.insert(pid);
            // The others were cut loose and moved there. The first one stays until all of it ends.
            next = first_below(pid);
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
#[path = "processes_model_tests.rs"]
mod tests;
