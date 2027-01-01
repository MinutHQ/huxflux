//! The browser in a restricted process, together with the driver that controls it.

use std::{path::PathBuf, process::Stdio};

use huxflux_hux::{Answered, Asked};
use huxflux_kernel::{Error, Result};
use huxflux_sandbox::{Back, PROXY_PORT, Places, Ready, Restricted, Rules};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use crate::{
    pages_box::{PATIENCE, Place, ended},
    pages_driver::{Driver, Found},
};

/// A picture of a large screen fits.
const LONGEST_ANSWER: u64 = 24 * 1024 * 1024;
/// The brackets keep it from finding itself.
const WITHOUT_SANDBOX: &str =
    "cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' '\\n' | grep -c -e '^--no-sandbo[x]'";

/// Both the browser and its driver, which are told what to do through `hux`.
pub(crate) struct Driven {
    found: Found,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    // The order matters: the process ends before its connections and folders do.
    _child: Child,
    _keep: Ready,
}

impl Driven {
    pub(crate) async fn start(place: &Place, rules: Rules) -> Result<(Self, Option<Back>)> {
        let Place { tool, driver, programs, path, home, scratch, .. } = place;
        let found = driver.find(programs, path, home).await?;
        let folder = |program: &PathBuf| program.parent().map(Into::into);
        let read = [Some(found.driver.clone()), folder(&found.browser)].into_iter().flatten().collect();
        let mut environment = driver.environment(&found, &format!("http://127.0.0.1:{PROXY_PORT}"));
        environment.insert("PATH".into(), "/usr/bin:/bin".into());
        let keep = tool.prepare(Restricted {
            home: home.clone(),
            scratch: scratch.clone(),
            folder: "/tmp".into(),
            program: String::new(),
            arguments: Vec::new(),
            environment,
            places: Places { read, ..Places::default() },
            sockets: Vec::new(),
            rules,
            tools: None,
            terminal: false,
            back: driver.stream.is_some(),
            makes_sandboxes: true,
        });
        let mut keep = keep.await?;
        let mut child = Command::new(&keep.program)
            .args(&keep.arguments)
            .env_clear()
            .envs(&keep.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(ended());
        };
        let back = keep.back.take();
        let output = BufReader::new(output);
        Ok((Self { found, input, output, _child: child, _keep: keep }, back))
    }

    pub(crate) async fn run(
        &mut self,
        driver: &Driver,
        name: &str,
        values: &[String],
    ) -> Result<Vec<Answered>> {
        let mut answers = Vec::new();
        for command in driver.commands(name, values, &self.found.driver)? {
            let answered = self.ask(command).await?;
            let has_failed = answered.code != 0;
            answers.push(answered);
            if has_failed {
                break;
            }
        }
        if name == "open" {
            self.check_sandbox().await?;
        }
        Ok(answers)
    }

    /// Drivers leave the browser's own sandbox out in some places, such as in containers.
    async fn check_sandbox(&mut self) -> Result<()> {
        let command = ["sh", "-c", WITHOUT_SANDBOX].map(Into::into).into();
        let found = self.ask(command).await?;
        if found.text.trim() == "0" {
            return Ok(());
        }
        let text = "The browser started without its own sandbox, so it was closed.";
        Err(Error::conflict("browser_unavailable", text))
    }

    async fn ask(&mut self, command: Vec<String>) -> Result<Answered> {
        let line = serde_json::to_string(&Asked { command })? + "\n";
        let answering = async {
            self.input.write_all(line.as_bytes()).await?;
            loop {
                let mut line = Vec::new();
                let read = (&mut self.output).take(LONGEST_ANSWER).read_until(b'\n', &mut line).await?;
                if read == 0 || !line.ends_with(b"\n") {
                    return Err(ended());
                }
                if let Ok(answered) = serde_json::from_slice(&line) {
                    return Ok(answered);
                }
            }
        };
        timeout(PATIENCE, answering).await.map_err(|_| ended())?
    }
}
