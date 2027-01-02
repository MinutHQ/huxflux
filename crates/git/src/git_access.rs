//! What an agent with limits gets of a repository. The rest could make Git run something outside of them.

use std::collections::BTreeMap;

use huxflux_kernel::Result;
use huxflux_vcs::{AgentAccess, Locked, Workspace};

use crate::git_command::{LOCAL, ask, git};

pub(crate) async fn agent_access(workspace: &Workspace) -> Result<AgentAccess> {
    let folder = &workspace.folder;
    let found =
        git(folder, &["rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir"], LOCAL).await?;
    let text = found.text();
    let mut lines = text.lines().map(std::path::PathBuf::from);
    let (own, shared) = (lines.next().unwrap_or_default(), lines.next().unwrap_or_default());
    let mut access = AgentAccess { environment: environment(folder).await?, ..AgentAccess::default() };
    if own == shared {
        access.protect = [
            ("config", Some("")),
            ("hooks", None),
            ("config.worktree", Some("")),
            // With another folder in it, Git would take its settings from there. This is what it means without the file.
            ("commondir", Some(".\n")),
            ("worktrees", None),
            ("modules", None),
        ]
        .map(|(name, content)| (own.join(name), content))
        .into();
        if !own.starts_with(folder) {
            access.change.push(own);
        }
        return Ok(access);
    }
    access.change = ["objects", "refs", "logs"].map(|name| shared.join(name)).into();
    for folder in &access.change {
        tokio::fs::create_dir_all(folder).await?;
    }
    access.protect.push((folder.join(".git"), Some("")));
    let settings = ["commondir", "gitdir", "config.worktree"];
    access.protect.extend(settings.map(|name| (own.join(name), Some(""))));
    access.change.push(own);
    // Git takes this lock whenever it deletes a reference, also one that is only in this workspace. Without it, an
    // agent could never finish a cherry-pick.
    access.locked.push(Locked {
        file: shared.join("packed-refs"),
        lock: shared.join("packed-refs.lock"),
        draft: shared.join("packed-refs.new"),
    });
    access.read.push(shared);
    Ok(access)
}

/// Its own settings file can hold passwords and commands, so only these are passed on.
async fn environment(folder: &std::path::Path) -> Result<BTreeMap<String, String>> {
    let mut settings = vec![
        // These would change files that are closed, or keep running.
        ("gc.auto", "0".to_owned()),
        ("maintenance.auto", "false".into()),
        ("branch.autoSetupMerge", "false".into()),
    ];
    for name in ["user.name", "user.email"] {
        let answer = ask(folder, &["config", "--get", name], LOCAL).await?;
        if answer.succeeded {
            settings.push((name, answer.text()));
        }
    }
    let mut environment = BTreeMap::from([("GIT_CONFIG_COUNT".to_owned(), settings.len().to_string())]);
    for (index, (name, value)) in settings.into_iter().enumerate() {
        environment.insert(format!("GIT_CONFIG_KEY_{index}"), name.into());
        environment.insert(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    Ok(environment)
}
