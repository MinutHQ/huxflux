//! What the installer finds on this computer.

use std::path::{Path, PathBuf};

use tokio::{fs, process::Command};

use crate::{cli_service::earlier_service, cli_settings::Settings};

pub(crate) struct Found {
    /// The titles of the coding agents.
    agents: Vec<String>,
    git: Option<String>,
    has_github: bool,
    earlier: Option<PathBuf>,
}

impl Found {
    pub(crate) async fn look(settings: &Settings, user_home: &Path) -> Self {
        let mut agents = Vec::new();
        for harness in settings.harnesses() {
            if matches!(harness.installed(settings.path()).await, Ok(Some(_))) {
                agents.push(harness.title.clone());
            }
        }
        let earlier = user_home.join("huxflux");
        let has_data = fs::try_exists(earlier.join("huxflux.db")).await.unwrap_or(false);
        Self {
            agents,
            git: says("git", settings).await.map(|said| said.replace("git version", "Git")),
            has_github: says("gh", settings).await.is_some(),
            earlier: has_data.then_some(earlier),
        }
    }

    pub(crate) fn has_earlier(&self) -> bool {
        self.earlier.is_some()
    }

    /// A line for each, with a mark that says whether something is missing.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines: Vec<_> = self.agents.iter().map(|agent| format!("✓ {agent}")).collect();
        if lines.is_empty() {
            lines.push("! No coding agent yet. The app shows how to install one.".into());
        }
        lines.push(match &self.git {
            Some(git) => format!("✓ {git}"),
            None => "! Git is missing. Agents need it to work in your repositories.".into(),
        });
        if self.has_github {
            lines.push("✓ GitHub's command line, whose sign-in Huxflux can use".into());
        }
        if let Some(folder) = &self.earlier {
            let starts = if earlier_service().is_some() { ", which starts with this computer" } else { "" };
            lines.push(format!("✓ An earlier Huxflux in {}{starts}", folder.display()));
        }
        lines
    }
}

/// The first line of what its version command says.
async fn says(program: &str, settings: &Settings) -> Option<String> {
    let program = settings.path().iter().map(|folder| folder.join(program)).find(|path| path.is_file())?;
    let output = Command::new(program).arg("--version").output().await.ok()?;
    let said = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| said.lines().next().unwrap_or_default().trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_missing_is_said_and_what_nobody_needs_is_not() {
        let nothing = Found { agents: Vec::new(), git: None, has_github: false, earlier: None }.lines();
        assert_eq!(nothing.len(), 2, "{nothing:?}");
        assert!(nothing.iter().all(|line| line.starts_with('!')), "{nothing:?}");
        let agents = vec!["One".into(), "Two".into()];
        let all =
            Found { agents, git: Some("Git 2.43".into()), has_github: true, earlier: Some("/a".into()) };
        let all = all.lines();
        assert!(all.len() == 5 && all.iter().all(|line| line.starts_with('✓')), "{all:?}");
    }
}
