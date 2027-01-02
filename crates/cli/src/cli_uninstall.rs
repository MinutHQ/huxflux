//! Takes Huxflux off this computer. The user decides about the data.

use std::{
    env::home_dir,
    io::{ErrorKind, IsTerminal, stdin},
    path::Path,
};

use anyhow::{Context, bail};
use huxflux_releases::Programs;
use tokio::fs;

use crate::{
    cli_install::answer,
    cli_service::{State, remove, state},
    cli_settings::Settings,
    cli_terminal::Terminal,
};

const WHAT_IS_LOST: &str = "conversations, settings, files, and the workspaces of agents with everything in them that \
was not pushed";
/// All that we make in the folder for data. The user may have chosen one that has other things too.
const OURS: [&str; 8] =
    ["crashes", "hub", "logins", "logs", "restricted-plugins", "runner", "sandboxes", "settings.json"];

/// Your data stays, unless you say otherwise
#[derive(Debug, clap::Args)]
pub(crate) struct UninstallArguments {
    /// Also delete all data, without asking
    #[arg(long, conflicts_with = "keep_data")]
    delete_data: bool,
    /// Keep the data, without asking
    #[arg(long)]
    keep_data: bool,
}

#[expect(clippy::print_stdout, reason = "for the user")]
pub(crate) async fn uninstall(settings: &Settings, arguments: &UninstallArguments) -> anyhow::Result<()> {
    let user_home = home_dir().context("there is no home folder")?;
    let (home, programs) = (&settings.home, Programs::new(&settings.home));
    let now = state(settings).await;
    if matches!(now, Ok(State::Elsewhere)) {
        bail!("Huxflux runs in a terminal. Stop it there, and then run this again.");
    }
    let is_asked = !arguments.delete_data && !arguments.keep_data && stdin().is_terminal();
    let deletes = arguments.delete_data || (is_asked && wants_to_delete(home).await?);
    if matches!(now, Ok(State::InBackground | State::Off { is_set_up: true })) {
        remove(settings).await?;
    }
    Terminal::of_user(&user_home, settings.path()).take_back(&programs.link().join("huxflux")).await?;
    delete(&home.join("programs")).await?;
    if deletes {
        huxflux_chrome::forget_computer(&user_home, home).await?;
        for name in OURS {
            delete(&home.join(name)).await?;
        }
        // Stays if the user has something of their own in there.
        fs::remove_dir(home).await.ok();
        println!("Huxflux and its data are gone from this computer.");
    } else {
        println!("Huxflux is gone from this computer. Your data is still in {}.", home.display());
        println!("Install it again, and everything is as it was.");
    }
    Ok(())
}

/// Needs the whole word, because nothing brings it back.
#[expect(clippy::print_stdout, reason = "for the user")]
async fn wants_to_delete(home: &Path) -> anyhow::Result<bool> {
    println!("Also delete your data in {}? That is {WHAT_IS_LOST}.", home.display());
    println!("Type `delete` to delete it, or press Enter to keep it.");
    Ok(answer().await? == "delete")
}

async fn delete(path: &Path) -> anyhow::Result<()> {
    let removed = match fs::symlink_metadata(path).await {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path).await,
        Ok(_) => fs::remove_file(path).await,
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("delete {}", path.display()))
        }
        _ => Ok(()),
    }
}
