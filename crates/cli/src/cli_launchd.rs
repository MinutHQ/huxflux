//! The user's own services on a Mac. What `launchctl` says is for people and can change, so only whether it knows
//! something counts.

use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, bail};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

use crate::cli_service::{Manager, Plan, SECONDS_TO_STOP};

pub(crate) struct Launchd;

#[async_trait::async_trait]
impl Manager for Launchd {
    fn name(&self, other: Option<&str>) -> String {
        // The earlier version is called `com.huxflux.server`.
        let name = "com.huxflux.background";
        other.map_or_else(|| name.into(), |other| format!("{name}.{other}"))
    }

    fn file(&self, name: &str) -> PathBuf {
        format!("Library/LaunchAgents/{name}.plist").into()
    }

    fn text(&self, plan: &Plan) -> String {
        let words = plan.command.iter().map(|word| format!("\n    <string>{}</string>", escaped(word)));
        let variables = plan
            .variables
            .iter()
            .map(|(name, value)| format!("\n    <key>{name}</key>\n    <string>{}</string>", escaped(value)));
        format!(
            include_str!("launchd.plist"),
            name = escaped(&plan.name),
            words = words.collect::<String>(),
            variables = variables.collect::<String>(),
            seconds = SECONDS_TO_STOP,
        )
    }

    async fn is_running(&self, plan: &Plan) -> anyhow::Result<bool> {
        Ok(launchctl(&["print", &target(plan).await?]).await?.0)
    }

    async fn start(&self, plan: &Plan) -> anyhow::Result<()> {
        // In case the user switched it off in the system's settings earlier.
        launchctl(&["enable", &target(plan).await?]).await?;
        let file = plan.file.to_str().context("the home folder needs a name in plain text")?;
        let (is_done, said) = launchctl(&["bootstrap", &domain().await?, file]).await?;
        if !is_done {
            bail!("macOS didn't accept it: {}. You have to be signed in at this Mac itself.", said.trim());
        }
        Ok(())
    }

    async fn stop(&self, plan: &Plan) -> anyhow::Result<()> {
        if !self.is_running(plan).await? {
            return Ok(());
        }
        let (_, said) = launchctl(&["bootout", &target(plan).await?]).await?;
        let ending = async {
            while self.is_running(plan).await? {
                sleep(Duration::from_millis(100)).await;
            }
            anyhow::Ok(())
        };
        let patience = Duration::from_secs(u64::from(SECONDS_TO_STOP) + 5);
        timeout(patience, ending).await.with_context(|| format!("it doesn't stop: {}", said.trim()))?
    }

    async fn forget(&self, _: &Plan) -> anyhow::Result<()> {
        Ok(())
    }

    async fn when(&self) -> &'static str {
        "It starts when you sign in to this Mac, and ends when you sign out."
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

async fn target(plan: &Plan) -> anyhow::Result<String> {
    Ok(format!("{}/{}", domain().await?, plan.name))
}

/// Everything of the user who is signed in.
async fn domain() -> anyhow::Result<String> {
    let output = Command::new("/usr/bin/id").arg("-u").output().await?;
    Ok(format!("gui/{}", String::from_utf8(output.stdout)?.trim()))
}

/// Whether it worked, and what it said.
async fn launchctl(words: &[&str]) -> anyhow::Result<(bool, String)> {
    let output = Command::new("/bin/launchctl").args(words).stdin(Stdio::null()).output().await?;
    Ok((output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_service::tests::plan;

    #[test]
    fn names_with_signs_of_their_own_stay_what_they_are() {
        let text = Launchd.text(&plan(&Launchd, "/tmp/a & <b>", None));
        for part in [
            "<string>start</string>\n    <string>--in-background</string>",
            "<string>--home</string>\n    <string>/tmp/a &amp; &lt;b&gt;</string>",
            "<key>LANG</key>\n    <string>sv_SE.UTF-8</string>",
            "<key>PATH</key>\n    <string>/opt/homebrew/bin:/usr/local/bin:/home/me/.local/bin:",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
}
