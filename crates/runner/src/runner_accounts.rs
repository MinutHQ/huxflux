//! More than one login for a harness. Each account has folders here, in which the harness keeps its own login. Nothing
//! here opens one.

use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use huxflux_harness::{Accounts, Harness, Needs};
use huxflux_kernel::{Account, AccountId, Error, Result};
use huxflux_protocol::{NO_SIGN_OUT, SignOut};
use huxflux_sandbox::Protected;
use tokio::{fs, process::Command, time::timeout};

use crate::{
    runner_apart::{make_real, show},
    runner_commands::Tools,
    runner_limits::{Extra, NEEDS_APART},
    runner_setup::Setup,
};

/// It only forgets a login, but tells its service first.
const SIGNING_OUT: Duration = Duration::from_secs(25);

/// Both have the same folders in them as the user's home.
pub(crate) struct AccountFolders {
    /// What the harness uses without limits: conversations, and links to the user's settings.
    pub(crate) home: PathBuf,
    /// Only the login. Agents with limits get this one, and not `home`.
    pub(crate) login: PathBuf,
}

impl Setup {
    /// Made if they are missing. Then the harness says that the user has to sign in.
    pub(crate) async fn account_folders(&self, harness: &Harness, id: AccountId) -> Result<AccountFolders> {
        let (accounts, needs) = (self.accounts_of(harness)?, harness.needs.as_ref());
        let top = self.home.join("accounts").join(id.to_string());
        make_real(&top, Path::new("")).await?;
        only_for_the_user(&top).await?;
        let top = fs::canonicalize(&top).await?;
        let folders = AccountFolders { home: top.join("home"), login: top.join("login") };
        let all = needs.iter().flat_map(|needs| &needs.folders);
        for (folder, named) in all {
            make_real(&folders.home, Path::new(folder)).await?;
            make_real(&folders.login, Path::new(folder)).await?;
            remove_links(&folders.login.join(folder)).await?;
            for entry in shared(accounts, folder, &named.protect) {
                let place = Path::new(folder).join(entry);
                share(&self.user_home.join(&place), &folders.home.join(&place)).await?;
            }
        }
        for file in &accounts.login {
            keep_login(&folders.home, &folders.login, file).await?;
        }
        Ok(folders)
    }

    /// An error if the harness has no more than the login that the user already has.
    fn accounts_of<'a>(&self, harness: &'a Harness) -> Result<&'a Accounts> {
        let found = harness.accounts.as_ref().filter(|_| self.sandbox.is_none());
        found.ok_or_else(|| {
            let text = format!("{} can only have one account on this machine.", harness.title);
            Error::conflict("accounts_unsupported", text)
        })
    }

    pub(crate) fn can_have_accounts(&self, harness: &Harness) -> bool {
        self.accounts_of(harness).is_ok()
    }

    /// For an agent with limits: a home of its own in `own`, as it needs one for each workspace, and the login.
    pub(crate) async fn give_account(
        &self,
        harness: &Harness,
        needs: &Needs,
        (id, own): (AccountId, &Path),
        extra: &mut Extra,
    ) -> Result<BTreeMap<String, String>> {
        let accounts = self.accounts_of(harness)?;
        let AccountFolders { login, .. } = self.account_folders(harness, id).await?;
        make_real(own, Path::new("")).await?;
        let own = fs::canonicalize(own).await?;
        extra.change.extend([own.clone(), login.clone()]);
        let mut links = Vec::new();
        for (folder, named) in &needs.folders {
            make_real(&own, Path::new(folder)).await?;
            for entry in shared(accounts, folder, &named.protect) {
                let place = Path::new(folder).join(entry);
                let link = own.join(&place);
                // Only what it leads to can be seen inside, and not another link on the way.
                let real = fs::canonicalize(self.user_home.join(&place)).await.ok();
                let Some(real) = real else {
                    if fs::read_link(&link).await.is_ok() {
                        fs::remove_file(&link).await?;
                    }
                    continue;
                };
                show(&real, &link).await?;
                extra.read.push(real);
                links.push(link);
            }
            // The user's own command for signing out looks there, without limits.
            extra
                .protect
                .extend(named.protect.iter().map(|name| Protected::named(&login.join(folder), name)));
        }
        for file in &accounts.login {
            keep_login(&own, &login, file).await?;
            links.push(own.join(file));
        }
        // Elsewhere, an agent can replace them, but only in this home of its own. They are made again at each start.
        if NEEDS_APART {
            extra.on_mac.links.extend(links);
        }
        let mut environment = BTreeMap::new();
        if let Some(apart) = needs.apart.as_ref().filter(|_| NEEDS_APART) {
            for folder in &apart.kept {
                make_real(&own, Path::new(folder)).await?;
                extra.links.push((self.user_home.join(folder), own.join(folder)));
            }
            extra.on_mac.closed.extend(apart.closed.iter().map(|path| self.user_home.join(path)));
            environment = apart.environment(&own, &self.user_home);
        }
        environment.extend(accounts.environment(&own, &login));
        Ok(environment)
    }
}

impl Tools {
    /// Runs the harness's own command. What it prints is not kept, because nobody knows what is in there.
    pub(crate) async fn sign_out(&self, SignOut { harness, account }: SignOut) -> Result<()> {
        let harness = self.harness(&harness, Account::Added(account)).await?;
        let accounts = self.setup.accounts_of(&harness)?;
        let Some(script) = &accounts.sign_out else {
            let text = format!("{} has no command for signing out. Sign out in its terminal.", harness.title);
            return Err(Error::conflict(NO_SIGN_OUT, text));
        };
        // With the folder of the login itself. Some only delete the link to it otherwise.
        let login = self.setup.account_folders(&harness, account).await?.login;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).envs(&harness.environment).envs(accounts.environment(&login, &login));
        // Agents with limits can change the folder of the login, but not the one above it.
        command.current_dir(login.parent().unwrap_or(&login)).kill_on_drop(true);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let failed = |why: &str| {
            let text = format!("{} could not sign out: {why} Nothing was removed.", harness.title);
            Error::conflict("sign_out_failed", text)
        };
        match timeout(SIGNING_OUT, command.status()).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(_)) => Err(failed("its command failed.")),
            Ok(Err(_)) => Err(failed("its command could not start.")),
            Err(_) => Err(failed("its command took too long.")),
        }
    }
}

/// The settings of the user in this folder that every account gets.
fn shared<'a>(accounts: &'a Accounts, folder: &str, names: &'a [String]) -> impl Iterator<Item = &'a str> {
    let can_be_shared = move |name: &&str| {
        let path = Path::new(folder).join(name);
        !accounts.not_shared.iter().any(|closed| Path::new(closed) == path)
    };
    let names = names.iter().map(|name| name.trim_end_matches('/'));
    names.filter(can_be_shared).collect::<Vec<_>>().into_iter()
}

/// A link to one of the user's settings. What the harness put there itself stays.
async fn share(settings: &Path, link: &Path) -> Result<()> {
    let exists = fs::try_exists(settings).await?;
    match fs::symlink_metadata(link).await {
        Ok(found) if found.is_symlink() && !exists => Ok(fs::remove_file(link).await?),
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        Err(_) if exists => show(settings, link).await,
        Ok(_) | Err(_) => Ok(()),
    }
}

/// A harness can have put a new file in place of the link. If that is the newest login, it moves to where it belongs.
async fn keep_login(home: &Path, login: &Path, file: &str) -> Result<()> {
    let (link, kept) = (home.join(file), login.join(file));
    let found = fs::symlink_metadata(&link).await.ok().filter(std::fs::Metadata::is_file);
    if let Some(found) = found {
        let known = fs::symlink_metadata(&kept).await.ok();
        // Another program of the same account can have renewed it since. The older one no longer works then.
        if known.is_none_or(|known| known.modified().ok() <= found.modified().ok()) {
            fs::rename(&link, &kept).await?;
        }
    }
    show(&kept, &link).await
}

/// An agent with limits can change what is in there. A link would make the harness save a login somewhere else.
async fn remove_links(folder: &Path) -> Result<()> {
    let mut entries = fs::read_dir(folder).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_symlink() {
            fs::remove_file(entry.path()).await?;
        }
    }
    Ok(())
}

async fn only_for_the_user(folder: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700)).await?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_newest_login_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let (home, login) = (folder.path().join("home"), folder.path().join("login"));
        for folder in [&home, &login] {
            fs::create_dir(folder).await.unwrap();
        }
        let write = async |folder: &Path, text: &str, seconds| {
            let path = folder.join("a");
            fs::write(&path, text).await.unwrap();
            let time = std::time::UNIX_EPOCH + Duration::from_secs(seconds);
            fs::File::options()
                .write(true)
                .open(&path)
                .await
                .unwrap()
                .into_std()
                .await
                .set_modified(time)
                .unwrap();
        };
        let kept = async || fs::read_to_string(login.join("a")).await.unwrap();
        for (written, renewed, newest) in [(1, None, "own"), (5, Some(4), "own"), (6, Some(7), "renewed")] {
            write(&home, "own", written).await;
            if let Some(renewed) = renewed {
                write(&login, "renewed", renewed).await;
            }
            keep_login(&home, &login, "a").await.unwrap();
            assert_eq!(kept().await, newest, "{written} {renewed:?}");
            assert_eq!(fs::read_link(home.join("a")).await.unwrap(), login.join("a"));
            fs::remove_file(home.join("a")).await.unwrap();
        }
    }
}
