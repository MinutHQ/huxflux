//! Whether the end of a process was a crash, and what to call it.

use std::process::ExitStatus;

use huxflux_protocol::CrashEnd;

/// What the system, a user or a service manager sends to ask a program to stop.
const ASKED: [i32; 3] = [1, 2, 15];

/// A process that stopped as it should, or that something else asked to stop, didn't crash.
pub fn is_crash(status: ExitStatus) -> bool {
    !status.success() && !signal(status).is_some_and(|signal| ASKED.contains(&signal))
}

pub fn end_of(status: ExitStatus) -> CrashEnd {
    let (code, signal) = (status.code(), signal(status));
    let text = match (code, signal) {
        (_, Some(signal)) => match meaning(signal) {
            Some(meaning) => format!("ended by signal {signal}: {meaning}"),
            None => format!("ended by signal {signal}"),
        },
        (Some(code), None) => format!("ended with code {code}"),
        (None, None) => "ended in an unknown way".into(),
    };
    CrashEnd { code, signal, text }
}

#[cfg(unix)]
fn signal(status: ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

#[cfg(not(unix))]
const fn signal(_: ExitStatus) -> Option<i32> {
    None
}

/// Linux and the Mac agree about these numbers.
const fn meaning(signal: i32) -> Option<&'static str> {
    match signal {
        4 => Some("it ran code that this processor doesn't know"),
        6 => Some("it gave up by itself"),
        8 => Some("an impossible calculation"),
        9 => Some("something killed it. The system does that when memory runs out"),
        11 => Some("it used memory that isn't its own"),
        _ => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn only_an_end_that_nobody_asked_for_is_a_crash() {
        let (exit, signal) = (|code: i32| ExitStatus::from_raw(code << 8), ExitStatus::from_raw);
        for (status, expected) in [
            (exit(0), false),
            (signal(15), false),
            (signal(2), false),
            (signal(1), false),
            (exit(1), true),
            (exit(101), true),
            (signal(9), true),
            (signal(6), true),
            (signal(11), true),
        ] {
            assert_eq!(is_crash(status), expected, "{status}");
        }
    }

    #[test]
    fn an_end_is_told_with_its_number_and_in_words() {
        let end = end_of(ExitStatus::from_raw(9));
        assert_eq!((end.code, end.signal), (None, Some(9)));
        assert!(end.text.contains("signal 9") && end.text.contains("memory"), "{}", end.text);
        let end = end_of(ExitStatus::from_raw(3 << 8));
        assert_eq!((end.code, end.signal, end.text.as_str()), (Some(3), None, "ended with code 3"));
    }
}
