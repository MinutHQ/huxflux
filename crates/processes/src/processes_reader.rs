#[cfg(not(target_os = "linux"))]
use std::{collections::HashSet, io};

use crate::{
    processes_model::{Identity, Program, Root},
    processes_words::Described as Words,
};

pub use crate::processes_words::Described;

#[cfg(target_os = "linux")]
pub(crate) use linux::{family, is_alive};

/// Reads what runs, and remembers what can't change, so that reading again costs little. Blocks for a moment.
#[derive(Debug, Default)]
pub struct Reader {
    /// How the marks begin that count here. Others belong to another Huxflux on this computer.
    marks: String,
    #[cfg(target_os = "linux")]
    system: linux::System,
}

impl Reader {
    pub fn new(marks: impl Into<String>) -> Self {
        Self { marks: marks.into(), ..Self::default() }
    }
}

#[cfg(not(target_os = "linux"))]
impl Reader {
    pub fn read(&mut self, _: &[Root]) -> io::Result<Vec<Program>> {
        let _ = &self.marks;
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn describe(&mut self, _: &Program) -> Option<Words> {
        None
    }

    pub fn below(_: Identity) -> io::Result<HashSet<Identity>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn server(_: u16, _: &[Identity]) -> io::Result<Option<crate::Way>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn identity(_: u32) -> Option<Identity> {
        None
    }
}

#[cfg(target_os = "linux")]
#[expect(
    clippy::disallowed_methods,
    reason = "files that the system makes up in memory, on a thread that may block"
)]
mod linux {
    use std::{
        collections::{HashMap, HashSet, VecDeque},
        fs, io,
        io::BufReader,
        path::PathBuf,
        sync::Arc,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{Identity, Program, Reader, Root, Words};
    use crate::{
        MARK,
        processes_helpers::talks_with,
        processes_model::{Owner, Port, Process, Processes, Reach, owners, programs, reach},
        processes_sockets::{Socket, Way, listening, way_to},
        processes_words::{described, is_only_a_shell},
    };

    /// A new process can still have what it is about to close, and only later what it opens.
    const LOOKS_AT_NEW: u8 = 2;
    const LOOKS_AT_SAME: u8 = 10;

    #[derive(Debug, Default)]
    pub(super) struct System {
        known: HashMap<Identity, Known>,
        /// Listening sockets of this computer's network that belong to none of ours.
        foreign: HashSet<u64>,
        /// Those of programs with limits.
        closed: HashMap<String, Closed>,
        parents: HashMap<u32, u32>,
    }

    /// Asking what listens takes more than a millisecond, however small the network is. So it happens only when there
    /// are other sockets than before, and sometimes, as one can begin to listen late.
    #[derive(Debug, Default)]
    struct Closed {
        held: HashSet<u64>,
        listening: Vec<Socket>,
        looks: u8,
    }

    /// What doesn't change while a process lives, once it is there.
    #[derive(Debug, Default)]
    struct Known {
        mark: Option<Arc<str>>,
        /// Where its variables were when the mark was looked for. A process that starts has none for a moment, or still
        /// those of its parent.
        environment: Option<(u64, u64)>,
        /// Only for those that belong to someone.
        network: Option<String>,
        sockets: HashSet<u64>,
        looks: u8,
        started_at_ms: Option<i64>,
    }

    impl Reader {
        /// Everything that was started here and still runs, oldest first. `Unsupported` on other systems.
        pub fn read(&mut self, roots: &[Root]) -> io::Result<Vec<Program>> {
            let mut all = Processes::new();
            let own_view = fs::read_link("/proc/self/ns/pid")?;
            for pid in numbers("/proc")? {
                // It can end at any moment, and then it isn't there.
                let Some(stat) = Stat::of(pid) else { continue };
                let id = Identity { pid, started: stat.started };
                let known = self.system.known.entry(id).or_default();
                if known.mark.is_none() && known.environment != Some(stat.environment) {
                    known.environment = Some(stat.environment);
                    let is_here = fs::read_link(at(pid, "ns/pid")).is_ok_and(|view| view == own_view);
                    known.mark = is_here.then(|| mark(pid, &self.marks)).flatten();
                }
                let memory = stat.memory;
                let process =
                    Process { started: id.started, parent: stat.parent, mark: known.mark.clone(), memory };
                all.insert(pid, process);
            }
            self.system.known.retain(|id, _| all.get(&id.pid).is_some_and(|now| now.started == id.started));
            let owners = owners(&all, roots);
            for (pid, process) in all.iter_mut().filter(|(pid, _)| owners.contains_key(pid)) {
                process.memory = memory(*pid).unwrap_or(process.memory);
            }
            let ports = self.system.ports(&all, &owners)?;
            self.system.parents = all.iter().map(|(pid, process)| (*pid, process.parent)).collect();
            Ok(programs(&all, &owners, roots, &ports, talks_with))
        }

        /// What to call a program of the last `read`. Reads its command now, because that can change.
        pub fn describe(&mut self, program: &Program) -> Option<Words> {
            let mut shown = program.top;
            let mut words = command(shown.pid);
            // A shell that only waits for one command says less than the command.
            while is_only_a_shell(&words) {
                let is_below = |one: &&Identity| self.system.parents.get(&one.pid) == Some(&shown.pid);
                let mut below = program.members.iter().filter(is_below);
                let (Some(only), None) = (below.next(), below.next()) else { break };
                let of_only = command(only.pid);
                if of_only.is_empty() {
                    break;
                }
                (shown, words) = (*only, of_only);
            }
            if words.is_empty() {
                words = vec![fs::read_to_string(at(shown.pid, "comm")).ok()?.trim_end().to_owned()];
            }
            // Calculated only once, because the result is a little different each time.
            let known = self.system.known.entry(program.top).or_default();
            let started_at_ms = known.started_at_ms.or_else(|| started_at_ms(program.top))?;
            known.started_at_ms = Some(started_at_ms);
            Some(described(&words, started_at_ms))
        }

        /// A process and all below it.
        pub fn below(top: Identity) -> io::Result<HashSet<Identity>> {
            let mut members = HashSet::from([top]);
            family(&mut members)?;
            Ok(members)
        }

        /// How to reach one of these processes at a port of this computer. None if it isn't surely one of them.
        pub fn server(port: u16, members: &[Identity]) -> io::Result<Option<Way>> {
            let table = |file: &str| Some(listening(BufReader::new(fs::File::open(file).ok()?)));
            let mut sockets = table("/proc/self/net/tcp").ok_or(io::ErrorKind::Unsupported)??;
            sockets.extend(table("/proc/self/net/tcp6").transpose()?.unwrap_or_default());
            let held = |id: &Identity| {
                // Looked at before the check, because a later process could have the same number.
                let sockets = open_sockets(id.pid);
                is_alive(*id).then_some(sockets)
            };
            Ok(way_to(&sockets, port, &members.iter().filter_map(held).flatten().collect()))
        }

        /// `None` if there is no such process.
        pub fn identity(pid: u32) -> Option<Identity> {
            Stat::of(pid).map(|stat| Identity { pid, started: stat.started })
        }
    }

    impl System {
        /// Where each of ours listens. Looks at the open files of a process only when something is new.
        fn ports(
            &mut self,
            all: &Processes,
            owners: &HashMap<u32, Owner>,
        ) -> io::Result<HashMap<u32, Vec<Port>>> {
            let mut networks: HashMap<String, Vec<Identity>> = HashMap::new();
            for pid in owners.keys() {
                let Some(started) = all.get(pid).map(|process| process.started) else { continue };
                let id = Identity { pid: *pid, started };
                let Some(known) = self.known.get_mut(&id) else { continue };
                if known.network.is_none() || known.looks < LOOKS_AT_NEW {
                    known.network = link(id.pid, "ns/net");
                }
                if let Some(network) = &known.network {
                    networks.entry(network.clone()).or_default().push(id);
                }
            }
            let own_network = fs::read_link("/proc/self/ns/net")?.to_string_lossy().into_owned();
            self.closed.retain(|network, _| networks.contains_key(network));
            let mut found: HashMap<u32, Vec<Port>> = HashMap::new();
            for (network, members) in networks {
                let is_own = network == own_network;
                let sockets = if is_own { self.look(&members) } else { self.look_inside(network, &members) };
                for id in members {
                    let Some(known) = self.known.get(&id) else { continue };
                    let held = sockets.iter().filter(|socket| known.sockets.contains(&socket.inode));
                    let ports: Vec<_> = held
                        .map(|socket| Port {
                            number: socket.port,
                            reach: if is_own { reach(socket.address) } else { Reach::Closed },
                        })
                        .collect();
                    if !ports.is_empty() {
                        found.insert(id.pid, ports);
                    }
                }
            }
            Ok(found)
        }

        /// Looks at the open files of our processes only if something new listens on this computer.
        fn look(&mut self, members: &[Identity]) -> Vec<Socket> {
            let sockets = sockets(members);
            let open: HashSet<u64> = sockets.iter().map(|socket| socket.inode).collect();
            self.foreign.retain(|inode| open.contains(inode));
            let is_held = |known: &HashMap<Identity, Known>, inode: &u64| {
                members.iter().filter_map(|id| known.get(id)).any(|known| known.sockets.contains(inode))
            };
            let has_news =
                open.iter().any(|inode| !self.foreign.contains(inode) && !is_held(&self.known, inode));
            for id in members {
                let Some(known) = self.known.get_mut(id) else { continue };
                if has_news || known.looks < LOOKS_AT_NEW {
                    known.looks = known.looks.saturating_add(1);
                    known.sockets = open_sockets(id.pid).intersection(&open).copied().collect();
                }
            }
            self.foreign.extend(open.iter().filter(|inode| !is_held(&self.known, inode)));
            sockets
        }

        fn look_inside(&mut self, network: String, members: &[Identity]) -> Vec<Socket> {
            let mut held = HashSet::new();
            for id in members {
                let Some(known) = self.known.get_mut(id) else { continue };
                known.looks = known.looks.saturating_add(1);
                known.sockets = open_sockets(id.pid);
                held.extend(known.sockets.iter().copied());
            }
            let closed = self.closed.entry(network).or_default();
            if closed.held != held {
                *closed = Closed { held, ..Closed::default() };
            }
            if !closed.held.is_empty() && (closed.looks < LOOKS_AT_NEW || closed.looks == LOOKS_AT_SAME) {
                closed.listening = sockets(members);
            }
            closed.looks = if closed.looks == LOOKS_AT_SAME { LOOKS_AT_NEW } else { closed.looks + 1 };
            closed.listening.clone()
        }
    }

    /// Adds everything below the given ones, as far as it isn't there yet.
    pub(crate) fn family(members: &mut HashSet<Identity>) -> io::Result<()> {
        let mut below: HashMap<u32, Vec<Identity>> = HashMap::new();
        for pid in numbers("/proc")? {
            if let Some(stat) = Stat::of(pid) {
                below.entry(stat.parent).or_default().push(Identity { pid, started: stat.started });
            }
        }
        let mut waiting: VecDeque<_> = members.iter().copied().collect();
        while let Some(above) = waiting.pop_front() {
            if !is_alive(above) {
                continue;
            }
            for id in below.remove(&above.pid).unwrap_or_default() {
                if id.started >= above.started && members.insert(id) {
                    waiting.push_back(id);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn is_alive(id: Identity) -> bool {
        Stat::of(id.pid).is_some_and(|stat| stat.started == id.started)
    }

    struct Stat {
        parent: u32,
        started: u64,
        memory: u64,
        /// Where its variables begin and end. Each program that it becomes puts them elsewhere.
        environment: (u64, u64),
    }

    impl Stat {
        /// `None` if it has ended, also while nobody has asked how yet.
        fn of(pid: u32) -> Option<Self> {
            let text = fs::read(at(pid, "stat")).ok()?;
            let text = String::from_utf8_lossy(&text);
            // The name before it can hold anything, also brackets.
            let mut fields = text.rsplit_once(')')?.1.split_ascii_whitespace();
            if matches!(fields.next()?, "Z" | "X") {
                return None;
            }
            let parent = fields.next()?.parse().ok()?;
            let started = fields.nth(17)?.parse().ok()?;
            let mut addresses = fields.skip(27).map(|field| field.parse().unwrap_or_default());
            let environment = (addresses.next().unwrap_or_default(), addresses.next().unwrap_or_default());
            Some(Self { parent, started, memory: 0, environment })
        }
    }

    fn at(pid: u32, file: &str) -> PathBuf {
        PathBuf::from(format!("/proc/{pid}/{file}"))
    }

    fn numbers(folder: impl Into<PathBuf>) -> io::Result<Vec<u32>> {
        let entries = fs::read_dir(folder.into())?.filter_map(Result::ok);
        Ok(entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect())
    }

    fn link(pid: u32, file: &str) -> Option<String> {
        Some(fs::read_link(at(pid, file)).ok()?.to_string_lossy().into_owned())
    }

    fn mark(pid: u32, start: &str) -> Option<Arc<str>> {
        let environment = fs::read(at(pid, "environ")).ok()?;
        let of_mark = |entry: &[u8]| {
            let value = entry.strip_prefix(MARK.as_bytes())?.strip_prefix(b"=")?;
            Some(Arc::from(std::str::from_utf8(value).ok().filter(|value| value.starts_with(start))?))
        };
        environment.split(|byte| *byte == 0).find_map(of_mark)
    }

    fn memory(pid: u32) -> Option<u64> {
        let text = fs::read_to_string(at(pid, "statm")).ok()?;
        let mut pages = text.split_ascii_whitespace().skip(1).map(|field| field.parse::<u64>().ok());
        let (resident, shared) = (pages.next()??, pages.next()??);
        Some(resident.saturating_sub(shared) * rustix::param::page_size() as u64)
    }

    fn command(pid: u32) -> Vec<String> {
        let text = fs::read(at(pid, "cmdline")).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        // Programs that rename themselves can leave the rest of it empty.
        let words = text.trim_end_matches('\0').split('\0').map(ToOwned::to_owned);
        words.filter(|_| !text.is_empty()).collect()
    }

    /// All of these share a network, so whichever still runs can answer.
    fn sockets(members: &[Identity]) -> Vec<Socket> {
        let read = |id: &Identity| {
            let of = |file| listening(BufReader::new(fs::File::open(at(id.pid, file)).ok()?)).ok();
            // The second one is missing on a computer without IPv6.
            Some([of("net/tcp")?, of("net/tcp6").unwrap_or_default()].concat())
        };
        members.iter().find_map(read).unwrap_or_default()
    }

    fn open_sockets(pid: u32) -> HashSet<u64> {
        let folder = at(pid, "fd");
        let inode = |number: u32| {
            let target = fs::read_link(folder.join(number.to_string())).ok()?;
            target.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
        };
        numbers(&folder).unwrap_or_default().into_iter().filter_map(inode).collect()
    }

    fn started_at_ms(id: Identity) -> Option<i64> {
        let text = fs::read_to_string("/proc/uptime").ok()?;
        let running: f64 = text.split_ascii_whitespace().next()?.parse().ok()?;
        let ticks = rustix::param::clock_ticks_per_second().max(1);
        let started_ms = id.started.checked_mul(1000)?.checked_div(ticks)?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "seconds since the start"
        )]
        let age_ms = ((running * 1000.0) as u64).saturating_sub(started_ms);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis();
        i64::try_from(now).ok()?.checked_sub_unsigned(age_ms)
    }
}
