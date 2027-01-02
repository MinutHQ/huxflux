//! Runs inside a restricted process, which has a network of its own with nothing in it. This opens ports there that
//! lead to sockets from outside, and starts the actual program.

use std::io;

use serde::{Deserialize, Serialize};

/// Set for `hux` when it should do this instead. The program that it starts doesn't get it.
pub const INSIDE: &str = "HUXFLUX_INSIDE";

const UNCLEAR: &str = "this version of `hux` doesn't fit the rest of Huxflux";

/// What to do in there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inside {
    /// Ports, and the socket that each leads to.
    pub doors: Vec<(u16, String)>,
    /// A socket through which someone outside reaches the ports of programs in here.
    pub back: Option<String>,
    /// Ends what the program leaves running, where the system doesn't.
    pub keeper: Option<Keeper>,
    /// Empty to run one command after another instead: [`Asked`] on the input, and [`Answered`] on the output.
    pub command: Vec<String>,
}

/// For a Mac, where programs with limits share the processes of the computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keeper {
    /// A named pipe that someone outside holds open for as long as programs may run in here.
    pub pipe: String,
    /// A process outside. If it could be ended from in here, there would be no limits.
    pub outside: u32,
}

/// One line of JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub command: Vec<String>,
}

/// One line of JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub code: u8,
    /// Both of its outputs, the normal one first.
    pub text: String,
}

impl Inside {
    /// The value of that variable.
    pub fn as_text(&self) -> io::Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}

/// Returns when the program ends, with its exit code.
pub fn run_inside(plan: &str) -> io::Result<u8> {
    let plan = serde_json::from_str(plan).map_err(|_| io::Error::other(UNCLEAR))?;
    run(plan)
}

#[cfg(unix)]
use unix::run;

#[cfg(not(unix))]
fn run(_: Inside) -> io::Result<u8> {
    Err(io::Error::other("not supported"))
}

#[cfg(unix)]
#[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
mod unix {
    use std::{
        io::{self, BufRead, Read, Write, copy, stdin, stdout},
        net::{Shutdown, TcpListener, TcpStream},
        os::unix::{
            net::UnixStream,
            process::{CommandExt, ExitStatusExt},
        },
        process::{Command, ExitStatus, Stdio},
        thread::{sleep, spawn},
        time::Duration,
    };

    use super::{Answered, Asked, INSIDE, Inside};
    use crate::hux_keeper;

    const LONGEST_OUTPUT: u64 = 16 * 1024 * 1024;

    pub(super) fn run(plan: Inside) -> io::Result<u8> {
        if let Some(keeper) = plan.keeper {
            let Some((program, arguments)) = plan.command.split_first() else {
                return hux_keeper::keep(&keeper).map(|()| 0);
            };
            hux_keeper::start(keeper)?;
            // Takes the place of this process, so it returns only if that fails.
            return Err(named(program, &command(program, arguments).exec()));
        }
        for (port, socket) in plan.doors {
            let listener = TcpListener::bind(("127.0.0.1", port))?;
            spawn(move || {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => _ = lead_out(stream, &socket),
                        // Such as too many open files, which can pass.
                        Err(_) => sleep(Duration::from_millis(100)),
                    }
                }
            });
        }
        if let Some(socket) = plan.back {
            // Until nobody listens outside any more.
            spawn(move || while lead_in(&socket).is_ok() {});
        }
        let Some((program, arguments)) = plan.command.split_first() else { return one_after_another() };
        let status = command(program, arguments).status().map_err(|error| named(program, &error))?;
        Ok(code(status))
    }

    fn command(program: &str, arguments: &[String]) -> Command {
        let mut command = Command::new(program);
        command.args(arguments).env_remove(INSIDE);
        command
    }

    fn named(program: &str, error: &io::Error) -> io::Error {
        io::Error::new(error.kind(), format!("{program}: {error}"))
    }

    /// As shells say it.
    fn code(status: ExitStatus) -> u8 {
        let code = status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1);
        u8::try_from(code).unwrap_or(1)
    }

    /// Ends when the input does.
    fn one_after_another() -> io::Result<u8> {
        for line in stdin().lock().lines() {
            let asked: Asked = serde_json::from_str(&line?)?;
            let answered =
                output(&asked.command).unwrap_or_else(|error| Answered { code: 1, text: error.to_string() });
            let mut out = stdout().lock();
            writeln!(out, "{}", serde_json::to_string(&answered)?)?;
            out.flush()?;
        }
        Ok(0)
    }

    fn output(words: &[String]) -> io::Result<Answered> {
        let (program, arguments) = words.split_first().ok_or_else(|| io::Error::other("no command"))?;
        let mut command = command(program, arguments);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| named(program, &error))?;
        let problems = child.stderr.take().map(|problems| spawn(move || read(problems)));
        let mut text = child.stdout.take().map(read).unwrap_or_default();
        text.extend(problems.and_then(|reading| reading.join().ok()).unwrap_or_default());
        let status = child.wait()?;
        Ok(Answered { code: code(status), text: String::from_utf8_lossy(&text).into_owned() })
    }

    /// Reads all of it, or the program would wait, but keeps only the start.
    fn read(mut from: impl Read) -> Vec<u8> {
        let mut kept = Vec::new();
        from.by_ref().take(LONGEST_OUTPUT).read_to_end(&mut kept).ok();
        copy(&mut from, &mut io::sink()).ok();
        kept
    }

    fn lead_out(inside: TcpStream, socket: &str) -> io::Result<()> {
        join(inside, UnixStream::connect(socket)?)
    }

    /// Waits outside until someone there names a port. From in here, because a socket that programs in here could
    /// replace might lead whoever is outside to another one.
    fn lead_in(socket: &str) -> io::Result<()> {
        let mut outside = UnixStream::connect(socket)?;
        let mut port = [0; 2];
        if outside.read_exact(&mut port).is_err() {
            sleep(Duration::from_millis(100));
            return Ok(());
        }
        spawn(move || {
            let port = u16::from_be_bytes(port);
            let found =
                TcpStream::connect(("127.0.0.1", port)).or_else(|_| TcpStream::connect(("::1", port)));
            match found {
                Ok(inside) => outside.write_all(&[1]).and_then(|()| join(inside, outside)),
                Err(_) => outside.write_all(&[0]),
            }
        });
        Ok(())
    }

    fn join(inside: TcpStream, outside: UnixStream) -> io::Result<()> {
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
    fn a_plan_of_another_version_is_refused() {
        for bad in
            ["", "{}", r#"{"doors":[[99999,"/a"]],"command":[]}"#, r#"{"doors":[],"command":[],"more":1}"#]
        {
            assert_eq!(run_inside(bad).unwrap_err().to_string(), UNCLEAR, "{bad}");
        }
    }
}
