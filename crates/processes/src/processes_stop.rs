//! Ends a program with everything that it started.

use std::{io, time::Duration};

use crate::Identity;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub async fn stop(_: Identity, _: Duration) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use readable::stop;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod readable {
    use std::collections::HashSet;

    use rustix::process::{Pid, Signal};
    use tokio::{
        task::spawn_blocking,
        time::{Instant, sleep},
    };

    use super::{Duration, Identity, io};
    use crate::processes_reader::{family, is_alive};

    const PAUSE: Duration = Duration::from_millis(50);
    /// How often to end by force what appears meanwhile, before giving up.
    const TRIES: u32 = 40;

    /// Asks everything to end, and ends by force what is left after `patience`. False if something still runs then.
    pub async fn stop(top: Identity, patience: Duration) -> io::Result<bool> {
        let mut members = HashSet::from([top]);
        let mut asked = HashSet::new();
        let end = Instant::now() + patience;
        while Instant::now() < end {
            members = alive(members).await?;
            if members.is_empty() {
                return Ok(true);
            }
            for id in members.iter().filter(|id| !asked.contains(*id)) {
                signal(*id, Signal::TERM);
                // One that was paused could not react.
                signal(*id, Signal::CONT);
            }
            asked.extend(members.iter().copied());
            sleep(PAUSE).await;
        }
        for _ in 0..TRIES {
            members = alive(members).await?;
            if members.is_empty() {
                return Ok(true);
            }
            for id in &members {
                signal(*id, Signal::KILL);
            }
            sleep(PAUSE).await;
        }
        Ok(false)
    }

    /// With those that they started since.
    async fn alive(mut members: HashSet<Identity>) -> io::Result<HashSet<Identity>> {
        let look = move || {
            family(&mut members)?;
            members.retain(|id| is_alive(*id));
            Ok(members)
        };
        spawn_blocking(look).await?
    }

    fn signal(id: Identity, signal: Signal) {
        let Some(pid) = i32::try_from(id.pid).ok().and_then(Pid::from_raw) else { return };
        send(pid, id, signal);
    }

    #[cfg(target_os = "linux")]
    fn send(pid: Pid, id: Identity, signal: Signal) {
        use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};

        // From here on it means one process, whoever gets the number after it.
        let Ok(process) = pidfd_open(pid, PidfdFlags::empty()) else { return };
        if is_alive(id) {
            // Fails if it has ended.
            pidfd_send_signal(&process, signal).ok();
        }
    }

    /// A Mac can't hold a process. Its numbers go up to 99998 before one is used again, so the moment between the two
    /// calls is no danger.
    #[cfg(target_os = "macos")]
    fn send(pid: Pid, id: Identity, signal: Signal) {
        if is_alive(id) {
            rustix::process::kill_process(pid, signal).ok();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn another_process_with_the_same_number_is_left_alone() {
            let mut other =
                tokio::process::Command::new("sleep").arg("60").kill_on_drop(true).spawn().unwrap();
            let id = Identity { pid: other.id().unwrap(), started: 1 };
            assert!(stop(id, Duration::ZERO).await.unwrap(), "what was meant doesn't run");
            signal(id, Signal::KILL);
            sleep(PAUSE).await;
            assert!(other.try_wait().unwrap().is_none());
        }
    }
}
