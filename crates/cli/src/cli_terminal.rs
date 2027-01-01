//! Makes `huxflux` a command in the user's terminal, and takes that back.

use std::{
    env::var_os,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::Context;
use tokio::{fs, io::AsyncWriteExt};

const MARK: &str = "# Added by Huxflux";

/// What a new terminal of the user reads.
#[derive(Debug)]
pub(crate) struct Terminal {
    /// Has the command.
    folder: PathBuf,
    path: Vec<PathBuf>,
    profile: PathBuf,
    line: String,
}

/// How the user starts Huxflux from now on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ready {
    Now,
    /// Only once a new terminal has read this file.
    InNewTerminal(PathBuf),
    /// Another program with this name comes first, or is in the way.
    Another(PathBuf),
}

impl Terminal {
    pub(crate) fn of_user(user_home: &Path, path: &[PathBuf]) -> Self {
        let shell = var_os("SHELL").map(PathBuf::from).unwrap_or_default();
        let shell = shell.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        Self::new(user_home, path, shell, var_os("ZDOTDIR").map(PathBuf::from))
    }

    fn new(user_home: &Path, path: &[PathBuf], shell: &str, zsh: Option<PathBuf>) -> Self {
        let export = r#"export PATH="$HOME/.local/bin:$PATH""#;
        let (profile, line) = match shell {
            "zsh" => (zsh.unwrap_or_else(|| user_home.into()).join(".zshrc"), export),
            "bash" if cfg!(target_os = "macos") => (user_home.join(".bash_profile"), export),
            "bash" => (user_home.join(".bashrc"), export),
            "fish" => {
                (user_home.join(".config/fish/conf.d/huxflux.fish"), "fish_add_path \"$HOME/.local/bin\"")
            }
            _ => (user_home.join(".profile"), export),
        };
        let line = format!("{line} {MARK}");
        Self { folder: user_home.join(".local/bin"), path: path.into(), profile, line }
    }

    fn command(&self) -> PathBuf {
        self.folder.join("huxflux")
    }

    /// `program` stays the same when the version changes.
    #[cfg(unix)]
    pub(crate) async fn add(&self, program: &Path) -> anyhow::Result<Ready> {
        let command = self.command();
        fs::create_dir_all(&self.folder).await?;
        if !self.is_ours(program).await {
            // A link that leads nowhere is of no use to anyone.
            if fs::symlink_metadata(&command).await.is_ok() && fs::try_exists(&command).await? {
                return Ok(Ready::Another(command));
            }
            remove(&command).await?;
            fs::symlink(program, &command).await?;
        }
        let mut found = self.path.iter().map(|folder| folder.join("huxflux"));
        if self.path.contains(&self.folder) {
            let first = found.find(|path| path.is_file()).filter(|first| *first != command);
            return Ok(first.map_or(Ready::Now, Ready::Another));
        }
        self.extend_profile().await.with_context(|| self.profile.display().to_string())?;
        Ok(Ready::InNewTerminal(self.profile.clone()))
    }

    #[cfg(not(unix))]
    pub(crate) async fn add(&self, program: &Path) -> anyhow::Result<Ready> {
        Ok(Ready::Another(program.into()))
    }

    async fn is_ours(&self, program: &Path) -> bool {
        fs::read_link(self.command()).await.is_ok_and(|to| to == program)
    }

    /// Only ever adds at the end, because the rest is the user's.
    async fn extend_profile(&self) -> anyhow::Result<()> {
        let content = self.profile_content().await?;
        if content.lines().any(|line| line == self.line) {
            return Ok(());
        }
        fs::create_dir_all(self.profile.parent().context("no folder")?).await?;
        let mut file = fs::OpenOptions::new().create(true).append(true).open(&self.profile).await?;
        let start = if content.is_empty() || content.ends_with('\n') { "" } else { "\n" };
        file.write_all(format!("{start}{}\n", self.line).as_bytes()).await?;
        Ok(file.flush().await?)
    }

    async fn profile_content(&self) -> anyhow::Result<String> {
        match fs::read(&self.profile).await {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
            content => Ok(String::from_utf8_lossy(&content?).into_owned()),
        }
    }

    /// The line in the profile stays while other programs are in the folder, because they may need it now.
    pub(crate) async fn take_back(&self, program: &Path) -> anyhow::Result<()> {
        if self.is_ours(program).await {
            remove(&self.command()).await?;
        }
        // Works only if nothing is in there.
        if fs::remove_dir(&self.folder).await.is_err() && fs::try_exists(&self.folder).await? {
            return Ok(());
        }
        let Ok(content) = fs::read_to_string(&self.profile).await else { return Ok(()) };
        let added = format!("{}\n", self.line);
        let rest = content.replacen(&added, "", 1);
        if rest.is_empty() {
            return remove(&self.profile).await;
        }
        if rest != content {
            fs::write(&self.profile, rest).await?;
        }
        Ok(())
    }
}

async fn remove(path: &Path) -> anyhow::Result<()> {
    match fs::remove_file(path).await {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| path.display().to_string())
        }
        _ => Ok(()),
    }
}

#[cfg(all(test, unix))]
#[expect(clippy::disallowed_methods, clippy::unwrap_used, reason = "short test helpers")]
mod tests {
    use std::fs::{create_dir_all, read_to_string, write};

    use tempfile::TempDir;

    use super::*;

    const LINE: &str = "export PATH=\"$HOME/.local/bin:$PATH\" # Added by Huxflux\n";

    struct User {
        home: TempDir,
        program: PathBuf,
    }

    impl User {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let program = home.path().join("current/huxflux");
            create_dir_all(program.parent().unwrap()).unwrap();
            write(&program, "").unwrap();
            Self { home, program }
        }

        fn terminal(&self, path: &[&str]) -> Terminal {
            let path: Vec<_> = path.iter().map(|folder| self.home.path().join(folder)).collect();
            Terminal::new(self.home.path(), &path, "zsh", None)
        }

        fn profile(&self) -> PathBuf {
            self.home.path().join(".zshrc")
        }
    }

    #[tokio::test]
    async fn the_profile_gets_one_line_and_loses_only_that() {
        let user = User::new();
        write(user.profile(), "alias a=b").unwrap();
        let terminal = user.terminal(&["bin"]);
        for _ in 0..2 {
            let ready = terminal.add(&user.program).await.unwrap();
            assert_eq!(ready, Ready::InNewTerminal(user.profile()));
        }
        assert_eq!(read_to_string(user.profile()).unwrap(), format!("alias a=b\n{LINE}"));
        terminal.take_back(&user.program).await.unwrap();
        assert_eq!(read_to_string(user.profile()).unwrap(), "alias a=b\n");
        assert!(!terminal.command().is_symlink());
    }

    #[tokio::test]
    async fn a_profile_that_only_we_wrote_goes_away_again() {
        let user = User::new();
        let terminal = user.terminal(&[]);
        terminal.add(&user.program).await.unwrap();
        terminal.take_back(&user.program).await.unwrap();
        assert!(!user.profile().exists());
    }

    #[tokio::test]
    async fn the_line_stays_while_other_programs_need_it() {
        let user = User::new();
        let terminal = user.terminal(&[]);
        terminal.add(&user.program).await.unwrap();
        write(user.home.path().join(".local/bin/other"), "").unwrap();
        terminal.take_back(&user.program).await.unwrap();
        assert_eq!(read_to_string(user.profile()).unwrap(), LINE);
    }

    #[tokio::test]
    async fn nothing_is_written_if_the_folder_is_known() {
        let user = User::new();
        let ready = user.terminal(&[".local/bin"]).add(&user.program).await.unwrap();
        assert_eq!((ready, user.profile().exists()), (Ready::Now, false));
    }

    #[tokio::test]
    async fn another_program_with_the_name_is_kept_and_named() {
        let user = User::new();
        create_dir_all(user.home.path().join("npm")).unwrap();
        let first = user.home.path().join("npm/huxflux");
        write(&first, "").unwrap();
        let ready = user.terminal(&["npm", ".local/bin"]).add(&user.program).await.unwrap();
        assert_eq!(ready, Ready::Another(first));

        let user = User::new();
        let terminal = user.terminal(&[".local/bin"]);
        create_dir_all(&terminal.folder).unwrap();
        write(terminal.command(), "theirs").unwrap();
        assert_eq!(terminal.add(&user.program).await.unwrap(), Ready::Another(terminal.command()));
        terminal.take_back(&user.program).await.unwrap();
        assert_eq!(read_to_string(terminal.command()).unwrap(), "theirs");
    }

    #[tokio::test]
    async fn a_link_that_leads_nowhere_is_replaced() {
        let user = User::new();
        let terminal = user.terminal(&[".local/bin"]);
        create_dir_all(&terminal.folder).unwrap();
        std::os::unix::fs::symlink("/nowhere", terminal.command()).unwrap();
        assert_eq!(terminal.add(&user.program).await.unwrap(), Ready::Now);
    }

    #[test]
    fn each_shell_has_its_own_file() {
        let profile = |shell, zsh: Option<&str>| {
            Terminal::new(Path::new("/me"), &[], shell, zsh.map(Into::into)).profile
        };
        assert_eq!(profile("zsh", Some("/me/zsh")), Path::new("/me/zsh/.zshrc"));
        assert_eq!(profile("fish", None), Path::new("/me/.config/fish/conf.d/huxflux.fish"));
        assert_eq!(profile("", None), Path::new("/me/.profile"));
    }
}
