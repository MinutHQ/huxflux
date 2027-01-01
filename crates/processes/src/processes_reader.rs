#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::collections::{HashMap, VecDeque};
use std::{collections::HashSet, io};

#[cfg(target_os = "linux")]
pub(crate) use crate::processes_linux::{System, is_alive, parents};
#[cfg(target_os = "macos")]
pub(crate) use crate::processes_mac::{System, is_alive, parents};
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use crate::processes_model::Root;
use crate::processes_model::{Identity, Program};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::processes_words::{described, is_only_a_shell};

pub use crate::processes_words::Described;

/// Reads what runs, and remembers what can't change, so that reading again costs little. Blocks for a moment.
#[derive(Debug, Default)]
pub struct Reader {
    /// How the marks begin that count here. Others belong to another Huxflux on this computer.
    pub(crate) marks: String,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) system: System,
}

impl Reader {
    pub fn new(marks: impl Into<String>) -> Self {
        Self { marks: marks.into(), ..Self::default() }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Reader {
    pub fn read(&mut self, _: &[Root]) -> io::Result<Vec<Program>> {
        let _ = &self.marks;
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn describe(&mut self, _: &Program) -> Option<Described> {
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

/// `read`, `server` and `identity` are in the file of each system.
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Reader {
    /// What to call a program of the last `read`. Reads its command now, because that can change.
    pub fn describe(&mut self, program: &Program) -> Option<Described> {
        let mut shown = program.top;
        let mut words = self.system.command(shown);
        // A shell that only waits for one command says less than the command.
        while is_only_a_shell(&words) {
            let is_below = |one: &&Identity| self.system.parent(one.pid) == Some(shown.pid);
            let mut below = program.members.iter().filter(is_below);
            let (Some(only), None) = (below.next().copied(), below.next()) else { break };
            let of_only = self.system.command(only);
            if of_only.is_empty() {
                break;
            }
            (shown, words) = (only, of_only);
        }
        if words.is_empty() {
            words = vec![self.system.name(shown)?];
        }
        Some(described(&words, self.system.started_at_ms(program.top)?))
    }

    /// A process and all below it.
    pub fn below(top: Identity) -> io::Result<HashSet<Identity>> {
        let mut members = HashSet::from([top]);
        family(&mut members)?;
        Ok(members)
    }
}

/// Adds everything below the given ones, as far as it isn't there yet.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn family(members: &mut HashSet<Identity>) -> io::Result<()> {
    let mut below: HashMap<u32, Vec<Identity>> = HashMap::new();
    for (id, parent) in parents()? {
        below.entry(parent).or_default().push(id);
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
