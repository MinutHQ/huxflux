//! Reads what runs on a Mac, with the system's own `libproc` and `sysctl`. Only programs of this user are looked at.

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
};

use libproc::{
    bsd_info::BSDInfo,
    pid_rusage::{RUsageInfoV0, pidrusage},
    proc_pid::{name, pidinfo},
    processes::{ProcFilter, pids_by_type},
};
use rustix::process::{Pid, getsid, getuid};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};

use crate::{
    MARK,
    processes_mac_files::{listening, talks_with},
    processes_model::{Identity, Port, Process, Processes, Program, Root, owners, programs, reach},
    processes_reader::Reader,
    processes_sockets::{Socket, Way, way_to},
};

/// A new process still has the variables of its parent for a moment.
const LOOKS_AT_NEW: u8 = 2;
const HAS_ENDED: u32 = 5;
/// It takes over whoever has lost their parent.
const FIRST_PROCESS: u32 = 1;

#[derive(Debug, Default)]
pub(crate) struct System {
    known: HashMap<Identity, Known>,
    parents: HashMap<u32, u32>,
}

#[derive(Debug, Default)]
struct Known {
    mark: Option<Arc<str>>,
    /// The name when the mark was looked for. Each program that the process becomes has another.
    name: Vec<i8>,
    looks: u8,
    seen_with: Option<Arc<str>>,
}

struct Info {
    parent: u32,
    name: Vec<i8>,
    files: usize,
}

impl Reader {
    /// Everything that was started here and still runs, oldest first. `Unsupported` on other systems.
    pub fn read(&mut self, roots: &[Root]) -> io::Result<Vec<Program>> {
        let running = running()?;
        self.system.look_for_marks(&running, &self.marks);
        let mut all = Processes::new();
        for (id, info) in &running {
            let known = self.system.known.entry(*id).or_default();
            let process = Process {
                started: id.started,
                parent: info.parent,
                mark: known.mark.clone(),
                seen_with: known.seen_with.clone(),
                memory: 0,
            };
            all.insert(id.pid, process);
        }
        let owners = owners(&all, roots);
        let mut ports = HashMap::new();
        for (id, info) in &running {
            let Some(owner) = owners.get(&id.pid) else { continue };
            if let Some(known) = self.system.known.get_mut(id).filter(|_| owner.is_proven) {
                known.seen_with = Some(Arc::clone(&owner.mark));
            }
            if let Some(process) = all.get_mut(&id.pid) {
                process.memory = memory(id.pid).unwrap_or_default();
            }
            let open = listening(id.pid, info.files).into_iter();
            let open = open.map(|socket| Port { number: socket.port, reach: reach(socket.address) });
            ports.insert(id.pid, open.collect());
        }
        self.system.parents = running.iter().map(|(id, info)| (id.pid, info.parent)).collect();
        Ok(programs(&all, &owners, roots, &ports, talks_with))
    }

    /// How to reach one of these processes at a port of this computer. None if it isn't surely one of them, as far as
    /// programs of this user are concerned.
    pub fn server(port: u16, members: &[Identity]) -> io::Result<Option<Way>> {
        let (mut sockets, mut ours) = (Vec::new(), HashSet::new());
        for (id, info) in running()? {
            let at_port = |socket: &Socket| socket.port == port;
            let open: Vec<_> = listening(id.pid, info.files).into_iter().filter(at_port).collect();
            // After looking, because a later process could have the same number.
            if members.contains(&id) && is_alive(id) {
                ours.extend(open.iter().map(|socket| socket.inode));
            }
            sockets.extend(open);
        }
        Ok(way_to(&sockets, port, &ours))
    }

    /// `None` if there is no such process.
    pub fn identity(pid: u32) -> Option<Identity> {
        look_at(pid).map(|(id, _)| id)
    }
}

impl System {
    /// The system shows no variables of its own programs, such as `/bin/sh`.
    fn look_for_marks(&mut self, running: &[(Identity, Info)], start: &str) {
        let is_there: HashSet<_> = running.iter().map(|(id, _)| *id).collect();
        self.known.retain(|id, _| is_there.contains(id));
        let mut new = Vec::new();
        for (id, info) in running {
            let known = self.known.entry(*id).or_default();
            if known.mark.is_some() || (known.looks >= LOOKS_AT_NEW && known.name == info.name) {
                continue;
            }
            if known.name != info.name {
                known.name.clone_from(&info.name);
                known.looks = 0;
            }
            known.looks += 1;
            new.push(*id);
        }
        let wanted = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
        let Some(answer) = ask(&new, wanted) else { return };
        for id in new {
            let environment = answer.process(as_asked(id.pid)).map(sysinfo::Process::environ);
            let of_mark = |entry: &std::ffi::OsString| {
                let value = entry.to_str()?.strip_prefix(MARK)?.strip_prefix('=')?;
                Some(Arc::from(Some(value).filter(|value| value.starts_with(start))?))
            };
            let mark = environment.and_then(|all| all.iter().find_map(of_mark));
            // Otherwise it could be of a later process with the same number.
            if let Some(known) = self.known.get_mut(&id).filter(|_| is_alive(id)) {
                known.mark = mark;
            }
        }
    }

    /// As of the last look.
    pub(crate) fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }

    #[expect(clippy::unused_self, reason = "the same as on Linux")]
    pub(crate) fn command(&mut self, id: Identity) -> Vec<String> {
        let answer = ask(&[id], ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
        let process = answer.as_ref().and_then(|answer| answer.process(as_asked(id.pid)));
        let words = process.map(sysinfo::Process::cmd).unwrap_or_default();
        words.iter().map(|word| word.to_string_lossy().into_owned()).collect()
    }

    #[expect(clippy::unused_self, reason = "the same as on Linux")]
    pub(crate) fn name(&self, id: Identity) -> Option<String> {
        name(id.pid.cast_signed()).ok()
    }

    #[expect(clippy::unused_self, reason = "the same as on Linux")]
    pub(crate) fn started_at_ms(&mut self, id: Identity) -> Option<i64> {
        i64::try_from(id.started / 1000).ok()
    }
}

/// Each process with its parent.
pub(crate) fn parents() -> io::Result<Vec<(Identity, u32)>> {
    Ok(running()?.into_iter().map(|(id, info)| (id, info.parent)).collect())
}

pub(crate) fn is_alive(id: Identity) -> bool {
    Reader::identity(id.pid) == Some(id)
}

fn running() -> io::Result<Vec<(Identity, Info)>> {
    let all = pids_by_type(ProcFilter::ByRealUID { ruid: getuid().as_raw() })?;
    Ok(all.into_iter().filter_map(look_at).collect())
}

/// `None` if it has ended, also while nobody has asked how yet.
fn look_at(pid: u32) -> Option<(Identity, Info)> {
    let found: BSDInfo = pidinfo(pid.cast_signed(), 0).ok()?;
    if found.pbi_status == HAS_ENDED {
        return None;
    }
    let started = found.pbi_start_tvsec * 1_000_000 + found.pbi_start_tvusec;
    let mut parent = found.pbi_ppid;
    if parent == FIRST_PROCESS {
        // Only what it starts can be in its session, and nobody else gets its number before all of them have ended.
        let first = Pid::from_raw(pid.cast_signed()).and_then(|pid| getsid(Some(pid)).ok());
        let first = first.map(|first| first.as_raw_pid().cast_unsigned());
        parent = first.filter(|first| *first != pid).unwrap_or(parent);
    }
    let name = [&found.pbi_comm[..], &found.pbi_name[..]].concat();
    Some((Identity { started, pid }, Info { parent, name, files: found.pbi_nfiles as usize }))
}

/// Used only once, because it would keep the variables of everything that it ever saw.
fn ask(about: &[Identity], what: ProcessRefreshKind) -> Option<sysinfo::System> {
    let about: Vec<_> = about.iter().map(|id| as_asked(id.pid)).collect();
    let mut answer = sysinfo::System::new().ok()?;
    answer.refresh_processes_specifics(ProcessesToUpdate::Some(&about), false, what);
    Some(answer)
}

/// What the Activity Monitor shows too.
fn memory(pid: u32) -> Option<u64> {
    pidrusage::<RUsageInfoV0>(pid.cast_signed()).ok().map(|used| used.ri_phys_footprint)
}

fn as_asked(pid: u32) -> sysinfo::Pid {
    sysinfo::Pid::from_u32(pid)
}
