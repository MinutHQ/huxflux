use huxflux_kernel::{Error, MachineId, Result, SpoolId};
use huxflux_policy::Caller;
use huxflux_protocol::{Hello, PROTOCOL_VERSION, RunningAgent};
use serde::Serialize;
use utoipa::ToSchema;

pub(crate) const PAIRING_CODE_LIFETIME_MS: i64 = 10 * 60 * 1000;
const MAX_NAME: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Machine {
    pub id: MachineId,
    pub name: String,
    pub connected: bool,
    /// Unix time in milliseconds. Missing until it connects for the first time.
    pub last_seen_at_ms: Option<i64>,
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct PairingCode {
    pub code: String,
    pub expires_at_ms: i64,
}

/// What a runner reports when it connects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connected {
    pub machine: MachineId,
    pub running: Vec<RunningAgent>,
    /// Events may be missing, so compare with `running` instead of waiting for them.
    pub events_lost: bool,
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

pub(crate) fn check_protocol(hello: &Hello) -> Result<()> {
    if hello.protocol == PROTOCOL_VERSION {
        return Ok(());
    }
    let (theirs, ours) = (hello.protocol, PROTOCOL_VERSION);
    Err(Error::conflict(
        "unsupported_protocol",
        format!("The runner speaks protocol {theirs} and the hub {ours}. Update the older one."),
    ))
}

pub(crate) fn check_user(caller: Caller) -> Result<()> {
    match caller {
        Caller::User => Ok(()),
        Caller::Agent(_) => Err(Error::denied("user_only", "Only the user can add or remove machines.")),
    }
}

pub(crate) fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(Error::invalid("invalid_name", format!("Use a name of 1 to {MAX_NAME} characters.")));
    }
    Ok(name)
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
            running: vec![],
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
    fn names_are_trimmed_and_limited() {
        assert_eq!(check_name(" laptop ").ok(), Some("laptop"));
        assert!(check_name("  ").is_err());
        assert!(check_name(&"å".repeat(100)).is_ok());
        assert!(check_name(&"å".repeat(101)).is_err());
    }

    #[test]
    fn another_protocol_version_is_refused() {
        let hello = Hello { protocol: PROTOCOL_VERSION + 1, ..hello(SpoolId::generate(), 0) };
        assert_eq!(check_protocol(&hello).map_err(|error| error.code()), Err("unsupported_protocol"));
    }
}
