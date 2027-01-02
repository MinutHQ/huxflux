//! What a process has open on a Mac, as far as this crate asks for it.

use std::collections::HashSet;

use libproc::{
    file_info::{ListFDs, PIDFDInfo, PIDFDInfoFlavor, ProcFDInfo, ProcFDType, pidfdinfo},
    net_info::{ProcFileInfo, SockBufInfo, VInfoStat},
    proc_pid::listpidinfo,
};

use crate::{
    Identity,
    processes_sockets::{Socket, of_mac},
};

const INPUT: i32 = 0;
const OUTPUT: i32 = 1;
/// A process that was just made still has the input and output of its parent for a moment.
const AT_LEAST_MICROSECONDS: u64 = 1_000_000;
/// It can open more between the two questions.
const MORE: usize = 32;
const IS_TCP: i32 = 2;

/// `socket_fdinfo` of the system for a TCP socket. Without a union, so that reading it is always right: all of it is
/// numbers, whatever kind of socket it is.
#[repr(C)]
#[derive(Default)]
struct TcpFile {
    file: ProcFileInfo,
    status: VInfoStat,
    /// The same number in every process that has it open.
    socket: u64,
    _protocol_block: u64,
    _type_protocol_family: [i32; 3],
    _options_to_error: [i16; 8],
    _mark: u32,
    _buffers: [SockBufInfo; 2],
    kind: i32,
    _reserved: u32,
    _foreign_port: i32,
    port: i32,
    _generation: u64,
    _flags_and_flow: [u32; 2],
    versions: u8,
    _time_to_live: u8,
    _reserved_too: u32,
    _foreign_address: [u8; 16],
    address: [u8; 16],
    _version_4: u8,
    _version_6: [i32; 3],
    state: i32,
    /// Other kinds of sockets need more.
    _more: [[u64; 11]; 5],
}

impl PIDFDInfo for TcpFile {
    fn flavor() -> PIDFDInfoFlavor {
        PIDFDInfoFlavor::SocketInfo
    }
}

/// `pipe_fdinfo` of the system.
#[repr(C)]
#[derive(Default)]
struct PipeFile {
    file: ProcFileInfo,
    status: VInfoStat,
    this_end: u64,
    other_end: u64,
    _status: [i32; 2],
}

impl PIDFDInfo for PipeFile {
    fn flavor() -> PIDFDInfoFlavor {
        PIDFDInfoFlavor::PipeInfo
    }
}

/// Nothing if the system doesn't show them, as for programs of others.
fn open_files(pid: u32, about: usize) -> Vec<ProcFDInfo> {
    listpidinfo::<ListFDs>(pid.cast_signed(), about + MORE).unwrap_or_default()
}

pub(crate) fn listening(pid: u32, about: usize) -> Vec<Socket> {
    let sockets = open_files(pid, about);
    let sockets = sockets.iter().filter(|file| matches!(file.proc_fdtype.into(), ProcFDType::Socket));
    let listening = sockets.filter_map(|file| {
        let found: TcpFile = pidfdinfo(pid.cast_signed(), file.proc_fd).ok()?;
        (found.kind == IS_TCP)
            .then(|| of_mac(found.state, found.versions, found.port, found.address, found.socket))?
    });
    listening.collect()
}

/// As on Linux: whether the input and the output of `child` both lead to `parent`.
pub(crate) fn talks_with(parent: u32, child: Identity) -> bool {
    let pipe = |pid: u32, file| pidfdinfo::<PipeFile>(pid.cast_signed(), file).ok();
    let own = open_files(child.pid, 0);
    let mut of_parent = None;
    let mut leads_there = |end: i32| {
        let kind = own.iter().find(|file| file.proc_fd == end).map(|file| file.proc_fdtype.into());
        match kind {
            // Shells make none, so it came from the parent.
            Some(ProcFDType::Socket) => true,
            Some(ProcFDType::Pipe) => {
                let Some(pipe_of_child) = pipe(child.pid, end) else { return false };
                let ends = of_parent.get_or_insert_with(|| {
                    let files = open_files(parent, 1024);
                    let pipes =
                        files.iter().filter(|file| matches!(file.proc_fdtype.into(), ProcFDType::Pipe));
                    pipes
                        .filter_map(|file| pipe(parent, file.proc_fd))
                        .flat_map(|pipe| [pipe.this_end, pipe.other_end])
                        .collect::<HashSet<_>>()
                });
                // A shell that is kept open passes on its own end.
                ends.contains(&pipe_of_child.this_end)
            }
            _ => false,
        }
    };
    leads_there(INPUT)
        && leads_there(OUTPUT)
        && now().is_some_and(|now| now >= child.started + AT_LEAST_MICROSECONDS)
}

/// In microseconds since 1970, like the start of a process.
fn now() -> Option<u64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(now.as_micros()).ok()
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use libproc::net_info::SocketFDInfo;

    use super::*;

    #[test]
    fn a_socket_is_as_large_as_the_system_says() {
        assert_eq!(size_of::<TcpFile>(), size_of::<SocketFDInfo>());
    }
}
