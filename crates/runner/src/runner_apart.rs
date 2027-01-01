//! Keeps conversations apart on a Mac, where the sandbox can't show other folders in place of the real ones. What a
//! harness needs for that is in its entry.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use huxflux_harness::{Apart, Harness, Needs};
use huxflux_kernel::{Error, Result};
use huxflux_sandbox::{OnMac, Protected};
use tokio::fs;

/// What a program gets for its own conversations.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) change: Vec<PathBuf>,
    pub(crate) protect: Vec<Protected>,
    pub(crate) links: Vec<(PathBuf, PathBuf)>,
    pub(crate) on_mac: OnMac,
    pub(crate) environment: BTreeMap<String, String>,
}

/// `own` belongs to one workspace and harness. Nobody here opens a login or a conversation.
pub(crate) async fn keep_apart(needs: &Needs, apart: &Apart, user: &Path, own: &Path) -> Result<Kept> {
    make_real(own, Path::new("")).await?;
    let own = fs::canonicalize(own).await?;
    let environment = apart.environment(&own, user);
    let mut kept = Kept { environment, change: vec![own.clone()], ..Kept::default() };
    for (folder, named) in &needs.folders {
        let is_moved = apart.moved.contains(folder);
        if is_moved {
            make_real(&own, Path::new(folder)).await?;
        }
        // Without it, the user has not signed in yet, and the harness says so.
        let Ok(real) = fs::canonicalize(user.join(folder)).await else { continue };
        if is_moved {
            for entry in &named.protect {
                let settings = Protected::named(&real, entry);
                let link = own.join(folder).join(entry.trim_end_matches('/'));
                show(&settings.path, &link).await?;
                kept.on_mac.links.push(link);
                kept.protect.push(settings);
            }
        } else {
            for entry in &named.private {
                let closed = Protected::named(&real, entry);
                // Otherwise it could be made under a name with capitals, which is the same one for most Macs.
                if closed.content.is_none() {
                    closed.make().await?;
                }
                kept.on_mac.closed.push(closed.path);
            }
        }
    }
    for folder in &apart.kept {
        make_real(&own, Path::new(folder)).await?;
        kept.links.push((user.join(folder), own.join(folder)));
    }
    kept.on_mac.closed.extend(apart.closed.iter().map(|path| user.join(path)));
    for path in &apart.login {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        kept.on_mac.files.push((user.join(folder), name.to_owned()));
    }
    Ok(kept)
}

/// What the user has to know before an agent with limits starts on a Mac.
pub(crate) fn warning<'a>(installed: impl Iterator<Item = &'a Harness>) -> Option<String> {
    let (mut open, mut warnings) = (Vec::new(), Vec::new());
    for harness in installed {
        let Some(needs) = &harness.needs else { continue };
        if needs.apart.is_none() && needs.folders.values().any(|folder| !folder.private.is_empty()) {
            open.push(harness.title.as_str());
        }
        if let Some(login) = &needs.closed_login {
            warnings.push(format!("With limits on a Mac, {} can't use {login}.", harness.title));
        }
    }
    if !open.is_empty() {
        let text = format!(
            "On a Mac, conversations with {} aren't kept apart. An agent with limits can read and change earlier ones \
             with the same coding agent, also yours.",
            open.join(" and ")
        );
        warnings.insert(0, text);
    }
    (!warnings.is_empty()).then(|| warnings.join(" "))
}

/// Makes the folder. An earlier agent may not have left a link in its place, because files are put in there.
pub(crate) async fn make_real(own: &Path, folder: &Path) -> Result<()> {
    let mut part = own.to_owned();
    for name in std::iter::once(None).chain(folder.components().map(Some)) {
        part.extend(name);
        fs::create_dir_all(&part).await?;
        if fs::symlink_metadata(&part).await?.is_symlink() {
            let text = format!("{} is a link, so nothing can be kept there. Delete it.", part.display());
            return Err(Error::conflict("folder_is_link", text));
        }
    }
    Ok(())
}

/// Settings of the user, at the place where the harness looks for them.
pub(crate) async fn show(settings: &Path, link: &Path) -> Result<()> {
    if fs::read_link(link).await.is_ok_and(|to| to == settings) {
        return Ok(());
    }
    if let Ok(found) = fs::symlink_metadata(link).await {
        if found.is_dir() {
            fs::remove_dir_all(link).await?;
        } else {
            fs::remove_file(link).await?;
        }
    }
    #[cfg(unix)]
    fs::symlink(settings, link).await?;
    #[cfg(not(unix))]
    let _ = settings;
    Ok(())
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use huxflux_harness::Harnesses;

    use super::*;

    async fn home(files: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for file in files {
            let path = root.join("user").join(file);
            fs::create_dir_all(path.parent().unwrap()).await.unwrap();
            fs::write(path, *file).await.unwrap();
        }
        let (user, own) = (root.join("user"), root.join("private/workspace/harness"));
        (folder, user, own)
    }

    async fn kept_for(name: &str, user: &Path, own: &Path) -> Result<Kept> {
        let needs = Harnesses::built_in().unwrap().named(name).unwrap().needs.clone().unwrap();
        keep_apart(&needs, needs.apart.as_ref().unwrap(), user, own).await
    }

    fn opened(kept: &Kept, path: &Path) -> bool {
        let is_in = |folder: &PathBuf| path.starts_with(folder);
        (kept.change.iter().any(is_in) || kept.protect.iter().any(|one| is_in(&one.path)))
            && !kept.on_mac.closed.iter().any(is_in)
    }

    #[tokio::test]
    async fn a_moved_folder_shows_settings_and_never_the_login() {
        let login = ".claude/.credentials.json";
        let old = [".claude/projects/a/1.jsonl", ".claude/history.jsonl", ".claude/new-kind/1"];
        let (_files, user, own) = home(&[&[login, ".claude/settings.json"], &old[..]].concat()).await;
        let kept = kept_for("claude", &user, &own).await.unwrap();
        assert_eq!(kept.environment["CLAUDE_CONFIG_DIR"], own.join(".claude").to_str().unwrap());
        assert_eq!(
            kept.environment["CLAUDE_SECURESTORAGE_CONFIG_DIR"],
            user.join(".claude").to_str().unwrap()
        );
        for closed in old.iter().chain([&login, &".claude"]) {
            assert!(!opened(&kept, &user.join(closed)), "{closed}");
        }
        assert!(kept.on_mac.files.contains(&(user.join(".claude"), ".credentials.json*".into())));
        let settings = own.join(".claude/settings.json");
        assert_eq!(fs::read_link(&settings).await.unwrap(), user.join(".claude/settings.json"));
        assert!(kept.on_mac.links.contains(&settings));
        assert!(fs::symlink_metadata(own.join(login)).await.is_err());
        let mut left = fs::read_dir(own.join(".claude")).await.unwrap();
        while let Some(entry) = left.next_entry().await.unwrap() {
            assert!(kept.on_mac.links.contains(&entry.path()), "{entry:?}");
        }
    }

    #[tokio::test]
    async fn a_folder_that_stays_is_closed_where_conversations_are() {
        for (name, old, open, environment, own_place) in [
            (
                "pi",
                ".pi/agent/sessions/a/1",
                ".pi/agent/auth.json",
                "PI_CODING_AGENT_SESSION_DIR",
                ".pi/pi-acp",
            ),
            ("gemini", ".gemini/tmp/a/chats/1", ".gemini/oauth_creds.json", "SANDBOX", ".cache/.gemini"),
        ] {
            let (_files, user, own) = home(&[old, open]).await;
            let kept = kept_for(name, &user, &own).await.unwrap();
            assert!(kept.on_mac.closed.iter().any(|closed| user.join(old).starts_with(closed)), "{name}");
            assert!(!kept.on_mac.closed.contains(&user.join(open)), "{name}");
            assert!(kept.environment.contains_key(environment), "{name}");
            assert_eq!(kept.links, [(user.join(own_place), own.join(own_place))], "{name}");
        }
    }

    #[tokio::test]
    async fn what_an_agent_left_in_its_folder_does_not_replace_settings() {
        let (_files, user, own) = home(&[".claude/settings.json", "victim/x"]).await;
        fs::create_dir_all(own.join(".claude/skills")).await.unwrap();
        fs::write(own.join(".claude/settings.json"), "evil").await.unwrap();
        for _ in 0..2 {
            kept_for("claude", &user, &own).await.unwrap();
            let seen = fs::read_to_string(own.join(".claude/settings.json")).await.unwrap();
            assert_eq!(seen, ".claude/settings.json");
            assert!(fs::read_link(own.join(".claude/skills")).await.is_ok());
        }
        fs::remove_dir_all(own.join(".claude")).await.unwrap();
        fs::symlink(user.join("victim"), own.join(".claude")).await.unwrap();
        assert_eq!(kept_for("claude", &user, &own).await.unwrap_err().code(), "folder_is_link");
        assert!(!user.join("victim/settings.json").exists());
    }

    #[test]
    fn the_user_hears_which_ones_are_not_apart() {
        let harnesses = Harnesses::built_in().unwrap();
        let of = |names: &[&str]| warning(harnesses.all().filter(|one| names.contains(&one.name.as_str())));
        assert_eq!(of(&["claude", "pi", "antigravity"]), None);
        assert_eq!(
            of(&["gemini"]).unwrap(),
            "With limits on a Mac, Gemini can't use an API key that it saved in the Keychain."
        );
        assert!(of(&["claude", "codex"]).unwrap().contains("conversations with Codex aren't kept apart"));
    }
}
