//! In a sandbox: where the coding agents find the login that all sandboxes share. Their settings and conversations stay
//! in the sandbox. Nothing here reads a login.

use std::{collections::BTreeMap, io::ErrorKind, path::Path};

use huxflux_harness::{Harness, LoginAt};
use huxflux_kernel::Result;
use tokio::fs;

use crate::runner_commands::Setup;

impl Setup {
    /// What to add to the environment of these. Links are made again each time, because signing out removes them.
    pub(crate) async fn share_logins(
        &self,
        harnesses: impl Iterator<Item = &Harness>,
    ) -> Result<BTreeMap<String, String>> {
        let mut environment = BTreeMap::new();
        let Some(logins) = &self.logins else { return Ok(environment) };
        for harness in harnesses {
            let Some(login) = &harness.shared_login else { continue };
            let folder = logins.join(&harness.name);
            // Such as one that was added after this sandbox started.
            if !fs::try_exists(&folder).await? {
                continue;
            }
            environment.extend(login.environment.clone());
            match &login.at {
                LoginAt::Variable(name) => {
                    environment.insert(name.clone(), folder.to_string_lossy().into_owned());
                }
                LoginAt::Link(file) => link(&self.user_home.join(file), &folder).await?,
            }
        }
        Ok(environment)
    }
}

/// A login that the user made only for this sandbox stays.
async fn link(file: &Path, folder: &Path) -> Result<()> {
    let (Some(parent), Some(name)) = (file.parent(), file.file_name()) else { return Ok(()) };
    fs::create_dir_all(parent).await?;
    match fs::symlink(folder.join(name), file).await {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
        _ => Ok(()),
    }
}
