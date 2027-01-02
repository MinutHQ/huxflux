//! Chrome starts programs only as processes of its own, and speaks with them through their input and output. This passes
//! that on to the runner, and waits for it whenever it isn't there. It understands none of it.

use std::{
    io::{self, Read, Write},
    path::Path,
};

/// How Chrome calls a program that an extension may use: with the address of the extension.
const CALLED_BY_CHROME: &str = "chrome-extension://";

/// The name of the socket, next to the program as Chrome calls it.
pub const CHROME_SOCKET: &str = "socket";

pub fn is_from_chrome(first_argument: Option<&str>) -> bool {
    first_argument.is_some_and(|first| first.starts_with(CALLED_BY_CHROME))
}

/// Returns when Chrome doesn't need it any more.
pub fn run_for_chrome(
    program: &Path,
    input: impl Read,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    run(&program.with_file_name(CHROME_SOCKET), input, output)
}

#[cfg(not(unix))]
fn run(_: &Path, _: impl Read, _: impl Write) -> io::Result<()> {
    Err(io::Error::other("not supported"))
}

#[cfg(unix)]
use unix::run;

#[cfg(unix)]
mod unix {
    use std::{
        io::{self, BufRead, BufReader, Read, Write},
        net::Shutdown,
        os::unix::net::UnixStream,
        path::Path,
        sync::{Arc, Mutex, PoisonError},
        thread::{park_timeout, spawn},
        time::Duration,
    };

    /// Chrome itself takes no more than this.
    const LONGEST_TO_CHROME: u64 = 1024 * 1024;
    /// A picture of a page is the longest that an extension sends.
    const LONGEST_FROM_CHROME: u32 = 64 * 1024 * 1024;
    const TRY_AGAIN: Duration = Duration::from_secs(2);
    const GONE: &[u8] = br#"{"type":"gone"}"#;

    /// The connection with the runner, while there is one.
    type Line = Arc<Mutex<Option<UnixStream>>>;

    pub(super) fn run(
        socket: &Path,
        mut input: impl Read,
        output: impl Write + Send + 'static,
    ) -> io::Result<()> {
        let line = Line::default();
        let (to_chrome, socket) = (Arc::clone(&line), socket.to_owned());
        spawn(move || {
            // Without Chrome there is nobody to tell, and its end also ends the other direction.
            pass_to_chrome(&socket, &to_chrome, output).ok();
        });
        while let Some(mut message) = read(&mut input)? {
            message.push(b'\n');
            let mut line = line.lock().unwrap_or_else(PoisonError::into_inner);
            // What comes while the runner is away is dropped. The extension starts anew with each connection.
            if let Some(open) = line.as_mut()
                && open.write_all(&message).is_err()
            {
                open.shutdown(Shutdown::Both).ok();
                *line = None;
            }
        }
        Ok(())
    }

    fn pass_to_chrome(socket: &Path, line: &Line, mut output: impl Write) -> io::Result<()> {
        loop {
            if let Ok(stream) = UnixStream::connect(socket)
                && let Ok(writer) = stream.try_clone()
            {
                *line.lock().unwrap_or_else(PoisonError::into_inner) = Some(writer);
                let mut reader = BufReader::new(stream);
                while let Some(message) = next(&mut reader) {
                    write(&mut output, &message)?;
                }
                *line.lock().unwrap_or_else(PoisonError::into_inner) = None;
                write(&mut output, GONE)?;
            }
            park_timeout(TRY_AGAIN);
        }
    }

    /// One line, or nothing if the runner has gone.
    fn next(reader: &mut BufReader<UnixStream>) -> Option<Vec<u8>> {
        let mut message = Vec::new();
        reader.by_ref().take(LONGEST_TO_CHROME).read_until(b'\n', &mut message).ok()?;
        (message.pop() == Some(b'\n')).then_some(message)
    }

    fn write(output: &mut impl Write, message: &[u8]) -> io::Result<()> {
        let size = u32::try_from(message.len()).map_err(io::Error::other)?;
        output.write_all(&size.to_ne_bytes())?;
        output.write_all(message)?;
        output.flush()
    }

    fn read(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
        let mut size = [0; 4];
        match input.read_exact(&mut size) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            result => result?,
        }
        let size = u32::from_ne_bytes(size);
        if size > LONGEST_FROM_CHROME {
            return Err(io::Error::other("this message is too long"));
        }
        let mut message = vec![0; size as usize];
        input.read_exact(&mut message)?;
        Ok(Some(message))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn messages_are_framed_as_chrome_wants_and_too_long_ones_end_it() {
            let mut written = Vec::new();
            write(&mut written, b"{}").unwrap();
            write(&mut written, b"[1]").unwrap();
            let mut input = written.as_slice();
            assert_eq!(read(&mut input).unwrap().as_deref(), Some(b"{}".as_slice()));
            assert_eq!(read(&mut input).unwrap().as_deref(), Some(b"[1]".as_slice()));
            assert_eq!(read(&mut input).unwrap(), None);
            assert!(read(&mut u32::MAX.to_ne_bytes().as_slice()).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_extension_starts_it_this_way() {
        assert!(is_from_chrome(Some("chrome-extension://abc/")));
        for other in [None, Some("browser"), Some("--json"), Some("https://a.dev")] {
            assert!(!is_from_chrome(other), "{other:?}");
        }
    }
}
