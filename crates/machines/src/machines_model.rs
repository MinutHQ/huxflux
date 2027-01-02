use huxflux_kernel::{Error, MachineId, Result, SpoolId};
use huxflux_protocol::{AccessWay, Hello, KnownHarness, PROTOCOL_VERSION};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Machine {
    pub id: MachineId,
    pub name: String,
    pub connected: bool,
    /// The hub stopped it because nothing happened there. Whatever needs it wakes it.
    pub asleep: bool,
    /// Unix time in milliseconds. Missing until it connects for the first time.
    pub last_seen_at_ms: Option<i64>,
    pub version: Option<String>,
    /// Tells an app whether it runs on this computer, and nobody else which one it is. Missing if the machine has never
    /// connected or its system doesn't say it. The guide has how to compare it.
    pub computer: Option<String>,
    /// The coding agents it knows, as it last reported them.
    pub harnesses: Vec<KnownHarness>,
    /// Where agents on it run and how much they can access there, and what is missing for what doesn't work.
    pub access: Vec<AccessWay>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Resume {
    pub(crate) last_event: u64,
    pub(crate) events_lost: bool,
}

pub(crate) fn resume(spool: Option<SpoolId>, last_event: u64, hello: &Hello) -> Resume {
    match spool {
        None => Resume { last_event: 0, events_lost: false },
        Some(spool) if spool != hello.spool => Resume { last_event: 0, events_lost: true },
        // The runner's disk went back in time and it will use the same numbers again.
        Some(_) if hello.newest_event < last_event => {
            Resume { last_event: hello.newest_event, events_lost: true }
        }
        Some(_) => Resume { last_event, events_lost: false },
    }
}

/// A machine gets its update only after the hub has changed, so the version before must still be able to connect.
const OLDEST_PROTOCOL: u32 = 2;

pub(crate) fn check_protocol(hello: &Hello) -> Result<()> {
    if (OLDEST_PROTOCOL..=PROTOCOL_VERSION).contains(&hello.protocol) {
        return Ok(());
    }
    let (theirs, ours) = (hello.protocol, PROTOCOL_VERSION);
    Err(Error::conflict(
        "unsupported_protocol",
        format!("The runner speaks protocol {theirs} and the hub {ours}. Update the older one."),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(spool: SpoolId, newest_event: u64) -> Hello {
        Hello {
            protocol: PROTOCOL_VERSION,
            version: String::new(),
            spool,
            newest_event,
            capabilities: vec![],
            computer: None,
        }
    }

    #[test]
    fn continues_where_it_stopped_unless_the_runner_lost_events() {
        let (same, other) = (SpoolId::generate(), SpoolId::generate());
        let cases = [
            (None, 0, 5, 0, false),
            (Some(same), 5, 5, 5, false),
            (Some(same), 5, 9, 5, false),
            (Some(same), 5, 3, 3, true),
            (Some(other), 5, 9, 0, true),
        ];
        for (spool, saved, newest, last_event, events_lost) in cases {
            assert_eq!(resume(spool, saved, &hello(same, newest)), Resume { last_event, events_lost });
        }
    }

    #[test]
    fn another_protocol_version_is_refused() {
        let check = |protocol| {
            let hello = Hello { protocol, ..hello(SpoolId::generate(), 0) };
            check_protocol(&hello).map_err(|error| error.code())
        };
        assert_eq!((check(OLDEST_PROTOCOL), check(PROTOCOL_VERSION)), (Ok(()), Ok(())));
        for other in [OLDEST_PROTOCOL - 1, PROTOCOL_VERSION + 1] {
            assert_eq!(check(other), Err("unsupported_protocol"));
        }
    }
}
