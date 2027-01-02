//! Ends everything in the same limits once nobody outside needs it any more, also what detached itself. For a Mac,
//! whose system lets a program with limits end only what has the same limits.

use std::{
    env::{args_os, current_exe},
    fs::File,
    io::{self, Read},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process_group, test_kill_process},
};

use crate::hux_inside::{INSIDE, Inside, Keeper};

const NO_LIMITS: &str = "The limits don't hold here, so nothing was started.";

/// Starts this program once more, next to the one with the limits. In a group of its own, because whoever ends a
/// program usually ends its group.
#[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
pub(crate) fn start(keeper: Keeper) -> io::Result<()> {
    check(&keeper)?;
    let plan = Inside { keeper: Some(keeper), ..Inside::default() };
    let mut command = Command::new(current_exe()?);
    command.args(args_os().skip(1)).env(INSIDE, plan.as_text()?).process_group(0);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "as above")]
pub(crate) fn keep(keeper: &Keeper) -> io::Result<()> {
    check(keeper)?;
    // Without the pipe, whoever held it is gone already.
    if let Ok(mut pipe) = File::open(&keeper.pipe) {
        pipe.read_to_end(&mut Vec::new()).ok();
    }
    // The first process stands for all that this one may signal, which includes itself.
    Ok(kill_process_group(Pid::INIT, Signal::KILL)?)
}

/// The same signal without limits would end all programs of the user.
fn check(keeper: &Keeper) -> io::Result<()> {
    let outside = i32::try_from(keeper.outside).ok().and_then(Pid::from_raw);
    match outside.map(test_kill_process) {
        Some(Err(Errno::PERM)) => Ok(()),
        _ => Err(io::Error::other(NO_LIMITS)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test would end the whole session if the check didn't hold, so it asks only the check.
    #[test]
    fn without_limits_nothing_is_started_or_ended() {
        for outside in [std::process::id(), 0, u32::MAX] {
            let keeper = Keeper { pipe: "/dev/null".into(), outside };
            assert_eq!(check(&keeper).unwrap_err().to_string(), NO_LIMITS, "{outside}");
        }
    }
}
