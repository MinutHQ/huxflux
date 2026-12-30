//! Runs inside a restricted process, which has a network of its own with nothing in it. This opens ports there that
//! lead to sockets from outside, and starts the actual program.

use std::io;

use serde_json::{Value, json};

/// Set for `hux` when it should do this instead. The program that it starts doesn't get it.
pub const INSIDE: &str = "HUXFLUX_INSIDE";

const UNCLEAR: &str = "this version of `hux` doesn't fit the rest of Huxflux";

/// What to put in that variable. `doors` are ports, and the socket that each leads to.
pub fn inside(doors: &[(u16, String)], command: &[String]) -> String {
    json!({ "doors": doors, "command": command }).to_string()
}

type Doors = Vec<(u16, String)>;

fn understood(plan: &str) -> Option<(Doors, Vec<String>)> {
    let plan: Value = serde_json::from_str(plan).ok()?;
    let mut doors = Vec::new();
    for door in plan.get("doors")?.as_array()? {
        let port = u16::try_from(door.get(0)?.as_u64()?).ok()?;
        doors.push((port, door.get(1)?.as_str()?.to_owned()));
    }
    let words = plan.get("command")?.as_array()?.iter();
    let command = words.map(|word| word.as_str().map(ToOwned::to_owned)).collect::<Option<_>>()?;
    Some((doors, command))
}

/// Returns when the program ends, with its exit code.
#[cfg(unix)]
pub fn run_inside(plan: &str) -> io::Result<u8> {
    unix::run(plan)
}

#[cfg(not(unix))]
pub fn run_inside(plan: &str) -> io::Result<u8> {
    understood(plan)
        .map_or_else(|| Err(io::Error::other(UNCLEAR)), |_| Err(io::Error::other("not supported")))
}

#[cfg(unix)]
mod unix {
    use std::{
        io::{self, copy},
        net::{Shutdown, TcpListener, TcpStream},
        os::unix::{net::UnixStream, process::ExitStatusExt},
        thread::{sleep, spawn},
        time::Duration,
    };

    use super::{INSIDE, UNCLEAR, understood};

    #[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
    pub(super) fn run(plan: &str) -> io::Result<u8> {
        let (doors, command) = understood(plan).ok_or_else(|| io::Error::other(UNCLEAR))?;
        for (port, socket) in doors {
            let listener = TcpListener::bind(("127.0.0.1", port))?;
            spawn(move || {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => _ = connect(stream, &socket),
                        // Such as too many open files, which can pass.
                        Err(_) => sleep(Duration::from_millis(100)),
                    }
                }
            });
        }
        let (program, arguments) = command.split_first().ok_or_else(|| io::Error::other(UNCLEAR))?;
        let status = std::process::Command::new(program)
            .args(arguments)
            .env_remove(INSIDE)
            .status()
            .map_err(|error| io::Error::new(error.kind(), format!("{program}: {error}")))?;
        // As shells say it.
        let code = status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1);
        Ok(u8::try_from(code).unwrap_or(1))
    }

    fn connect(inside: TcpStream, socket: &str) -> io::Result<()> {
        let outside = UnixStream::connect(socket)?;
        let (mut from_inside, mut to_outside) = (inside.try_clone()?, outside.try_clone()?);
        spawn(move || {
            copy(&mut from_inside, &mut to_outside).ok();
            to_outside.shutdown(Shutdown::Write).ok();
        });
        let (mut from_outside, mut to_inside) = (outside, inside);
        spawn(move || {
            copy(&mut from_outside, &mut to_inside).ok();
            to_inside.shutdown(Shutdown::Write).ok();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_read_as_it_was_written() {
        let (doors, command) = (vec![(80, "/a b".to_owned())], vec!["sh".to_owned(), "\"x\"".to_owned()]);
        assert_eq!(understood(&inside(&doors, &command)), Some((doors, command)));
        for bad in ["", "{}", r#"{"doors":[[99999,"/a"]],"command":[]}"#, r#"{"doors":[],"command":[1]}"#] {
            assert_eq!(understood(bad), None, "{bad}");
        }
    }
}
