//! Gives an agent the hub's tools as the `hux` command, and the stand-in for the Keychain. Neither has a token: they
//! ask through a socket that belongs to one agent's program.

use std::{
    collections::BTreeMap,
    env::{join_paths, split_paths},
    io,
    path::{Path, PathBuf},
};

use huxflux_harness::{Harness, ToolServer};
use huxflux_hux::{KEYCHAIN_SOCKET, SOCKET};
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

/// Only `hux` is added to an agent's path, not the folder where Huxflux itself is.
fn folder(home: &Path) -> PathBuf {
    home.join("bin")
}

/// Has only `security`. It is on the path of harnesses with limits whose login is in the Keychain.
pub(crate) fn stand_in(home: &Path) -> PathBuf {
    home.join("keychain/security")
}

fn sockets(home: &Path) -> PathBuf {
    home.join("sockets")
}

/// Lets the program find `hux` and the socket.
fn tell(harness: &mut Harness, home: &Path, socket: &Path) -> Result<()> {
    find_first(&mut harness.environment, &folder(home))?;
    harness.environment.insert(SOCKET.into(), socket.to_string_lossy().into_owned());
    Ok(())
}

/// Puts a folder before all others where programs are looked up.
fn find_first(environment: &mut BTreeMap<String, String>, folder: &Path) -> Result<()> {
    let known = environment.get("PATH").cloned().unwrap_or_default();
    let path = join_paths([folder.to_owned()].into_iter().chain(split_paths(&known)))?;
    environment.insert("PATH".into(), path.to_string_lossy().into_owned());
    Ok(())
}

#[cfg(unix)]
pub(crate) use unix::{Socket, prepare};

#[cfg(unix)]
mod unix {
    use std::{os::unix::fs::DirBuilderExt, sync::Arc, time::Duration};

    use huxflux_chrome::Tab;
    use huxflux_pages::{Part, understood};
    use huxflux_protocol::USE_SITE;
    use reqwest::header::CONTENT_TYPE;
    use serde_json::{Value, json};
    use tempfile::TempPath;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{UnixListener, UnixStream},
        task::{JoinHandle, JoinSet},
        time::{sleep, timeout},
    };

    use super::{
        BTreeMap, Client, Harness, Hux, KEYCHAIN_SOCKET, Path, PathBuf, Result, ToolServer, find_first,
        folder, io, sockets, stand_in, tell,
    };
    use crate::{
        runner_keychain::{Keychain, MAX_ASKED},
        runner_pages::{BROWSER, Browser, Called, Kind, called, wanted},
    };

    const AT_ONCE: usize = 16;
    /// The hub accepts no more than this either.
    const MAX_REQUEST: u64 = 2 * 1024 * 1024;
    const PATIENCE: Duration = Duration::from_secs(100);

    /// Once, when the runner starts. Sockets that are still there belong to programs that have ended.
    #[expect(clippy::disallowed_methods, reason = "nothing else runs yet")]
    pub(crate) fn prepare(home: &Path, hux: &Hux) -> io::Result<()> {
        let keychain = stand_in(home);
        let keychain_folder = keychain.parent().unwrap_or(home);
        for old in [&sockets(home), &folder(home), keychain_folder] {
            match std::fs::remove_dir_all(old) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        // Other users of this machine must not reach them.
        std::fs::DirBuilder::new().mode(0o700).create(sockets(home))?;
        std::fs::DirBuilder::new().create(folder(home))?;
        std::fs::DirBuilder::new().create(keychain_folder)?;
        std::os::unix::fs::symlink(&hux.program, keychain)?;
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
        /// At least one of `hub` and `browser` is there, or it has nothing to offer.
        pub(crate) fn open(
            home: &Path,
            hux: &Hux,
            hub: Option<ToolServer>,
            browser: Option<Browser>,
            harness: &mut Harness,
        ) -> Result<Self> {
            let (listener, path) = listen(home)?;
            tell(harness, home, &path)?;
            let relay = Arc::new(Relay { http: hux.http.clone(), hub, browser });
            let answer = move |stream| Arc::clone(&relay).answer(stream);
            Ok(Self { server: tokio::spawn(serve(listener, answer)), _path: path })
        }

        /// For one program with limits. Gives the path of the socket.
        pub(crate) fn to_keychain(
            home: &Path,
            keychain: Keychain,
            environment: &mut BTreeMap<String, String>,
        ) -> Result<(Self, PathBuf)> {
            let (listener, path) = listen(home)?;
            let at = path.to_path_buf();
            find_first(environment, stand_in(home).parent().unwrap_or(home))?;
            environment.insert(KEYCHAIN_SOCKET.into(), at.to_string_lossy().into_owned());
            let keychain = Arc::new(keychain);
            let answer = move |stream| pass_login(Arc::clone(&keychain), stream);
            Ok((Self { server: tokio::spawn(serve(listener, answer)), _path: path }, at))
        }
    }

    /// Nothing that fails here is logged or reported.
    async fn pass_login(keychain: Arc<Keychain>, stream: UnixStream) {
        let (input, mut output) = stream.into_split();
        let mut line = Vec::new();
        let mut input = BufReader::new(input.take(MAX_ASKED));
        if let Ok(Ok(_)) = timeout(PATIENCE, input.read_until(b'\n', &mut line)).await
            && let Ok(mut answer) = serde_json::to_vec(&keychain.answer(&line).await)
        {
            answer.push(b'\n');
            output.write_all(&answer).await.ok();
        }
    }

    fn listen(home: &Path) -> io::Result<(UnixListener, TempPath)> {
        let file =
            tempfile::Builder::new().prefix("").make_in(sockets(home), |path| UnixListener::bind(path))?;
        Ok(file.into_parts())
    }

    async fn serve<F>(listener: UnixListener, answer: impl Fn(UnixStream) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut open = JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept(), if open.len() < AT_ONCE => match accepted {
                    Ok((stream, _)) => _ = open.spawn(answer(stream)),
                    // Such as too many open files, which can pass.
                    Err(_) => sleep(Duration::from_millis(100)).await,
                },
                Some(_) = open.join_next() => {}
            }
        }
    }

    struct Relay {
        http: Client,
        hub: Option<ToolServer>,
        browser: Option<Browser>,
    }

    enum InChrome {
        Done(Result<Vec<Part>>),
        /// What the hub answered.
        NotAllowed(Value),
    }

    fn called_with(tool: &str, arguments: &Value) -> Vec<u8> {
        let params = json!({ "name": tool, "arguments": arguments });
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })
            .to_string()
            .into_bytes()
    }

    impl Relay {
        async fn answer(self: Arc<Self>, stream: UnixStream) {
            let (input, mut output) = stream.into_split();
            let mut line = Vec::new();
            let mut input = BufReader::new(input.take(MAX_REQUEST));
            let read = timeout(PATIENCE, input.read_until(b'\n', &mut line)).await;
            let answer = match read {
                Ok(Ok(_)) if line.ends_with(b"\n") => self.call(line).await,
                Ok(Ok(size)) if size as u64 == MAX_REQUEST => Err("This is too much for one call."),
                _ => return,
            };
            let answer = answer.unwrap_or_else(|problem| json!({ "error": { "message": problem } }));
            // Fails if the command was ended, and then nobody waits for it.
            output.write_all(format!("{answer}\n").as_bytes()).await.ok();
        }

        /// This machine offers one tool itself, whose calls never reach the hub.
        async fn call(&self, request: Vec<u8>) -> std::result::Result<Value, &'static str> {
            let Some(browser) = &self.browser else { return self.pass_on(request).await };
            let asked: Value = serde_json::from_slice(&request).map_err(|_| "This is no call.")?;
            let text = |at: &str| asked.pointer(at).and_then(Value::as_str);
            if text("/params/name") == Some(BROWSER) {
                let words = wanted(asked.pointer("/params/arguments"));
                let done = match &browser.kind {
                    Kind::Own(pages) => pages.call(&words).await,
                    Kind::Chrome(tab) => match self.in_chrome(tab, &words).await? {
                        InChrome::Done(done) => done,
                        InChrome::NotAllowed(answer) => return Ok(answer),
                    },
                };
                return match called(done) {
                    Called::Answered(result) => Ok(json!({ "result": result })),
                    Called::Shown { title, picture } => self.keep(browser, &title, picture).await,
                };
            }
            if text("/method") != Some("tools/list") {
                return self.pass_on(request).await;
            }
            let mut listed = match self.hub {
                Some(_) => self.pass_on(request).await?,
                None => json!({ "result": { "tools": [] } }),
            };
            if let Some(Value::Array(tools)) = listed.pointer_mut("/result/tools") {
                tools.push(browser.described());
            }
            Ok(listed)
        }

        /// The hub decides each time what the agent may use there, so that the user can take it back at any moment.
        async fn in_chrome(
            &self,
            tab: &Tab,
            words: &[String],
        ) -> std::result::Result<InChrome, &'static str> {
            let (step, site) = match understood(words).and_then(|step| Ok((Tab::new_site(&step)?, step))) {
                Ok((site, step)) => (step, site),
                Err(problem) => return Ok(InChrome::Done(Err(problem))),
            };
            if let Some(help) = Tab::help(&step) {
                return Ok(InChrome::Done(Ok(help)));
            }
            let arguments = site.map_or_else(|| json!({}), |site| json!({ "site": site }));
            let answer = self.pass_on(called_with(USE_SITE, &arguments)).await?;
            let is_error = answer.pointer("/result/isError") == Some(&Value::Bool(true));
            let text = answer.pointer("/result/content/0/text").and_then(Value::as_str);
            let permit = text.filter(|_| !is_error).and_then(|text| serde_json::from_str(text).ok());
            // Anything but a permit is for the agent to read: what it waits for, or why it may not.
            let Some(permit) = permit else { return Ok(InChrome::NotAllowed(answer)) };
            Ok(InChrome::Done(tab.run(step, permit).await))
        }

        /// Asks the hub as the agent would, so the same rules apply, and it counts for the agent's task.
        async fn keep(
            &self,
            browser: &Browser,
            title: &str,
            picture: Vec<u8>,
        ) -> std::result::Result<Value, &'static str> {
            if self.hub.is_none() {
                return Err("Nothing was kept, because the tools of the hub are turned off for you.");
            }
            let shot = browser.shots.hold(browser.workspace, picture);
            let arguments = json!({
                "files": [shot.path], "kind": "image", "title": title,
                "text": format!("A screenshot of the agent's browser: {title}"),
            });
            self.pass_on(called_with("publish_artifact", &arguments)).await
        }

        /// The hub decides whether this agent may do it. Its refusals have the same form as errors of MCP.
        async fn pass_on(&self, request: Vec<u8>) -> std::result::Result<Value, &'static str> {
            let unclear = "The hub gave no answer. Check whether it was done before you try again.";
            let hub = self.hub.as_ref().ok_or("There is no such tool.")?;
            let post = self.http.post(&hub.url).bearer_auth(hub.token.reveal()).timeout(PATIENCE);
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
    use super::{BTreeMap, Harness, Hux, Path, PathBuf, Result, ToolServer, io, tell};
    use crate::runner_keychain::Keychain;

    pub(crate) fn prepare(_: &Path, _: &Hux) -> io::Result<()> {
        Ok(())
    }

    pub(crate) struct Socket;

    impl Socket {
        pub(crate) fn open(
            home: &Path,
            _: &Hux,
            _: Option<ToolServer>,
            _: Option<crate::runner_pages::Browser>,
            harness: &mut Harness,
        ) -> Result<Self> {
            tell(harness, home, home)?;
            Err(io::Error::other("this system isn't supported yet").into())
        }

        pub(crate) fn to_keychain(
            _: &Path,
            _: Keychain,
            _: &mut BTreeMap<String, String>,
        ) -> Result<(Self, PathBuf)> {
            Err(io::Error::other("only a Mac has a Keychain").into())
        }
    }
}
