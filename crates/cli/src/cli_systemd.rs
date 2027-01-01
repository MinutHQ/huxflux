//! The user's own services on Linux.

use std::{io::ErrorKind, path::PathBuf, process::Stdio};

use anyhow::bail;
use tokio::process::Command;

use crate::cli_service::{Manager, Plan, SECONDS_TO_STOP};

const ALWAYS: &str = "It starts with the computer, and goes on when you sign out.";
const WHILE_SIGNED_IN: &str = "It starts when you sign in, and ends when you sign out, because this computer ends your \
programs then. To keep it running, and to start it with the computer, allow that with: loginctl enable-linger";

pub(crate) struct Systemd;

#[async_trait::async_trait]
impl Manager for Systemd {
    fn name(&self, other: Option<&str>) -> String {
        // The earlier version is called `huxflux.service`.
        let name = "huxflux-background";
        other.map_or_else(|| format!("{name}.service"), |other| format!("{name}-{other}.service"))
    }

    fn file(&self, name: &str) -> PathBuf {
        format!(".config/systemd/user/{name}").into()
    }

    /// Programs that agents left running go on after it ends, as in a terminal and on a Mac. So only the first process
    /// is told to stop, and that stops the others.
    fn text(&self, plan: &Plan) -> String {
        let words: Vec<_> = plan.command.iter().map(|word| quoted(word)).collect();
        let variables = plan.variables.iter();
        let variables =
            variables.map(|(name, value)| format!("Environment={}\n", quoted(&format!("{name}={value}"))));
        format!(
            include_str!("systemd.service"),
            command = words.join(" "),
            variables = variables.collect::<String>(),
            seconds = SECONDS_TO_STOP,
        )
    }

    async fn is_running(&self, plan: &Plan) -> anyhow::Result<bool> {
        Ok(matches!(
            systemctl(&["is-active", &plan.name]).await?.1.trim(),
            "active" | "activating" | "deactivating"
        ))
    }

    async fn start(&self, plan: &Plan) -> anyhow::Result<()> {
        for words in [&["daemon-reload"][..], &["enable", &plan.name], &["start", &plan.name]] {
            let (is_done, said) = systemctl(words).await?;
            if !is_done {
                bail!("systemd didn't accept it: {}", said.trim());
            }
        }
        Ok(())
    }

    async fn stop(&self, plan: &Plan) -> anyhow::Result<()> {
        if self.is_running(plan).await? {
            let (is_done, said) = systemctl(&["stop", &plan.name]).await?;
            if !is_done {
                bail!("it doesn't stop: {}", said.trim());
            }
        }
        // Fails if it was never set up.
        systemctl(&["disable", &plan.name]).await?;
        Ok(())
    }

    async fn forget(&self, plan: &Plan) -> anyhow::Result<()> {
        systemctl(&["daemon-reload"]).await?;
        // Fails if it didn't end by a mistake.
        systemctl(&["reset-failed", &plan.name]).await?;
        Ok(())
    }

    async fn when(&self) -> &'static str {
        if lingers().await { ALWAYS } else { WHILE_SIGNED_IN }
    }
}

/// In quotes, where only these signs still mean something.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%"))
}

/// Whether services of this user also run while the user isn't signed in. Only the user decides that.
async fn lingers() -> bool {
    let Ok(id) = Command::new("id").arg("-u").output().await else { return false };
    let id = String::from_utf8_lossy(&id.stdout).trim().to_owned();
    let asked =
        Command::new("loginctl").args(["show-user", "--property=Linger", "--value", &id]).output().await;
    asked.is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).trim() == "yes")
}

/// Whether it worked, and what it said.
async fn systemctl(words: &[&str]) -> anyhow::Result<(bool, String)> {
    let asked = Command::new("systemctl").arg("--user").args(words).stdin(Stdio::null()).output().await;
    match asked {
        Ok(answer) => {
            let said = if answer.status.success() || answer.stderr.is_empty() {
                answer.stdout
            } else {
                answer.stderr
            };
            Ok((answer.status.success(), String::from_utf8_lossy(&said).into_owned()))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            bail!("This needs systemd, which isn't here. Keep `huxflux` running in another way.")
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_service::tests::plan;

    #[test]
    fn names_with_signs_of_their_own_stay_what_they_are() {
        let text = Systemd.text(&plan(&Systemd, r#"/tmp/a "b" %h \$HOME"#, None));
        for part in [
            r#""start" "--in-background" "--home" "/tmp/a \"b\" %%h \\$HOME" "--log" "info""#,
            "\nEnvironment=\"LANG=sv_SE.UTF-8\"\n",
            "\nEnvironment=\"PATH=/opt/homebrew/bin:/usr/local/bin:/home/me/.local/bin:",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        // With the colon, `$` is an ordinary sign.
        assert!(text.contains("\nExecStart=:\"/"), "{text}");
    }
}
