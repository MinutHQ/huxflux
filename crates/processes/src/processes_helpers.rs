//! Tells what a program keeps for itself from what it runs for somebody else.

use std::{fs, path::PathBuf};

use crate::Identity;

const INPUT: &str = "0";
const OUTPUT: &str = "1";
/// A process that was just made still has the input and output of its parent for a moment.
const AT_LEAST_SECONDS: u64 = 1;

/// Whether the input and the output of `child` both lead to `parent`, as with servers for tools and languages, and with
/// a shell that is kept open. A command has no input, or a file as its output, or a terminal.
#[expect(clippy::disallowed_methods, reason = "links that the system makes up in memory")]
pub(crate) fn talks_with(parent: u32, child: Identity) -> bool {
    let folder = |pid: u32| PathBuf::from(format!("/proc/{pid}/fd"));
    let leads_there = |end: &str| {
        let Ok(target) = fs::read_link(folder(child.pid).join(end)) else { return false };
        let name = target.to_string_lossy();
        // The other end of a socket has another name. Shells make none, so it came from the parent.
        name.starts_with("socket:")
            || name.starts_with("pipe:")
                && fs::read_dir(folder(parent)).is_ok_and(|all| {
                    all.flatten().any(|one| fs::read_link(one.path()).is_ok_and(|other| other == target))
                })
    };
    leads_there(INPUT) && leads_there(OUTPUT) && is_settled(child)
}

#[expect(clippy::disallowed_methods, reason = "a file that the system makes up in memory")]
fn is_settled(child: Identity) -> bool {
    let running = fs::read_to_string("/proc/uptime").ok();
    let seconds = running.and_then(|text| text.split('.').next()?.parse::<u64>().ok()).unwrap_or_default();
    let started = child.started.div_ceil(rustix::param::clock_ticks_per_second().max(1));
    seconds >= started + AT_LEAST_SECONDS
}
