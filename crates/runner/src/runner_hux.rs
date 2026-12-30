//! Gives an agent the hub's tools as the `hux` command. The command has no token: it asks here, through a socket
//! that belongs to one agent's program, and this passes the question on.

use std::{
    env::{join_paths, split_paths},
    io,
    path::{Path, PathBuf},
};

use huxflux_harness::{Harness, ToolServer};
use huxflux_hux::SOCKET;
use huxflux_kernel::Result;
use reqwest::Client;

/// What the runner needs to offer `hux`.
#[derive(Clone, Debug)]
pub struct Hux {
    pub program: PathBuf,
    /// Reaches the hub.
    pub http: Client,
}

/// Added to the first message that a program gets, because nothing else tells the agent.
pub(crate) const HINT: &str = "(Tools of Huxflux are available in your shell. Run `hux` to see them.)";

/// Text that starts like this is a command of the harness, and would get the hint as its argument.
pub(crate) fn takes_hint(message: &str) -> bool {
    !message.trim_start().starts_with('/')
}

/// Only `hux` is added to an agent's path, not the folder where Huxflux itself is.
fn folder(home: &Path) -> PathBuf {
    home.join("bin")
}

fn sockets(home: &Path) -> PathBuf {
    home.join("sockets")
}

/// Lets the program find `hux` and the socket.
fn tell(harness: &mut Harness, home: &Path, socket: &Path) -> Result<()> {
    let known = harness.environment.get("PATH").cloned().unwrap_or_default();
    let path = join_paths([folder(home)].into_iter().chain(split_paths(&known)))?;
    harness.environment.insert("PATH".into(), path.to_string_lossy().into_owned());
    harness.environment.insert(SOCKET.into(), socket.to_string_lossy().into_owned());
    Ok(())
}

#[cfg(unix)]
pub(crate) use unix::{Socket, prepare};

#[cfg(unix)]
mod unix {
    use std::{os::unix::fs::DirBuilderExt, sync::Arc, time::Duration};

    use huxflux_kernel::Token;
    use reqwest::header::CONTENT_TYPE;
    use serde_json::{Value, json};
    use tempfile::TempPath;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{UnixListener, UnixStream},
        task::{JoinHandle, JoinSet},
        time::{sleep, timeout},
    };

    use super::{Client, Harness, Hux, Path, Result, ToolServer, folder, io, sockets, tell};

    const AT_ONCE: usize = 16;
    /// The hub accepts no more than this either.
    const MAX_REQUEST: u64 = 2 * 1024 * 1024;
    const PATIENCE: Duration = Duration::from_secs(100);

    /// Once, when the runner starts. Sockets that are still there belong to programs that have ended.
    #[expect(clippy::disallowed_methods, reason = "nothing else runs yet")]
    pub(crate) fn prepare(home: &Path, hux: &Hux) -> io::Result<()> {
        for old in [sockets(home), folder(home)] {
            match std::fs::remove_dir_all(old) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        // Other users of this machine must not reach them.
        std::fs::DirBuilder::new().mode(0o700).create(sockets(home))?;
        std::fs::DirBuilder::new().create(folder(home))?;
        std::os::unix::fs::symlink(&hux.program, folder(home).join("hux"))
    }

    /// Ends when this is dropped.
    pub(crate) struct Socket {
        server: JoinHandle<()>,
        _path: TempPath,
    }

    impl Drop for Socket {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    impl Socket {
        pub(crate) fn open(home: &Path, hux: &Hux, hub: ToolServer, harness: &mut Harness) -> Result<Self> {
            let file = tempfile::Builder::new()
                .prefix("")
                .make_in(sockets(home), |path| UnixListener::bind(path))?;
            let (listener, path) = file.into_parts();
            tell(harness, home, &path)?;
            let relay = Relay { http: hux.http.clone(), url: hub.url, token: hub.token };
            Ok(Self { server: tokio::spawn(serve(listener, Arc::new(relay))), _path: path })
        }
    }

    async fn serve(listener: UnixListener, relay: Arc<Relay>) {
        let mut open = JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept(), if open.len() < AT_ONCE => match accepted {
                    Ok((stream, _)) => _ = open.spawn(Arc::clone(&relay).answer(stream)),
                    // Such as too many open files, which can pass.
                    Err(_) => sleep(Duration::from_millis(100)).await,
                },
                Some(_) = open.join_next() => {}
            }
        }
    }

    struct Relay {
        http: Client,
        url: String,
        token: Token,
    }

    impl Relay {
        async fn answer(self: Arc<Self>, stream: UnixStream) {
            let (input, mut output) = stream.into_split();
            let mut line = Vec::new();
            let mut input = BufReader::new(input.take(MAX_REQUEST));
            let read = timeout(PATIENCE, input.read_until(b'\n', &mut line)).await;
            let answer = match read {
                Ok(Ok(_)) if line.ends_with(b"\n") => self.pass_on(line).await,
                Ok(Ok(size)) if size as u64 == MAX_REQUEST => Err("This is too much for one call."),
                _ => return,
            };
            let answer = answer.unwrap_or_else(|problem| json!({ "error": { "message": problem } }));
            // Fails if the command was ended, and then nobody waits for it.
            output.write_all(format!("{answer}\n").as_bytes()).await.ok();
        }

        /// The hub decides whether this agent may do it. Its refusals have the same form as errors of MCP.
        async fn pass_on(&self, request: Vec<u8>) -> std::result::Result<Value, &'static str> {
            let unclear = "The hub gave no answer. Check whether it was done before you try again.";
            let post = self.http.post(&self.url).bearer_auth(self.token.reveal()).timeout(PATIENCE);
            let post = post.header(CONTENT_TYPE, "application/json").body(request);
            let response = post.send().await.map_err(|error| {
                if error.is_connect() {
                    "The hub can't be reached now. Nothing was done. Try again later."
                } else {
                    unclear
                }
            })?;
            response.json().await.map_err(|_| unclear)
        }
    }
}

#[cfg(not(unix))]
pub(crate) use other::{Socket, prepare};

#[cfg(not(unix))]
mod other {
    use super::{Harness, Hux, Path, Result, ToolServer, io, tell};

    pub(crate) fn prepare(_: &Path, _: &Hux) -> io::Result<()> {
        Ok(())
    }

    pub(crate) struct Socket;

    impl Socket {
        pub(crate) fn open(home: &Path, _: &Hux, _: ToolServer, harness: &mut Harness) -> Result<Self> {
            tell(harness, home, home)?;
            Err(io::Error::other("this system isn't supported yet").into())
        }
    }
}
