//! What a coding agent needs on top of what its user allows: its programs, its own folders and its login.

use std::collections::BTreeMap;

use huxflux_harness::{Harness, Launch, OwnFolder, ToolServer};
use huxflux_hux::SOCKET;
use huxflux_kernel::{Account, Error, Result};
use huxflux_protocol::Limits;
use huxflux_sandbox::{Instead, Protected, Ready};
use tokio::fs;

use crate::{
    runner_adapters::{adapter, program_folder},
    runner_apart::keep_apart,
    runner_commands::Tools,
    runner_hux::{Socket, stand_in},
    runner_keychain::Keychain,
    runner_limits::{Command, Extra, NEEDS_APART, Spot},
};

/// A harness with limits. The process keeps its connections while this is kept.
pub(crate) struct Limited {
    pub(crate) launch: Launch,
    pub(crate) tools: Option<ToolServer>,
    pub(crate) keep: Ready,
    /// Passes on its login, if that is in the Keychain.
    pub(crate) login: Option<Socket>,
}

impl Tools {
    pub(crate) async fn limit_harness(
        &self,
        harness: &Harness,
        account: Account,
        limits: &Limits,
        place: Spot<'_>,
        tools: Option<ToolServer>,
    ) -> Result<Option<Limited>> {
        if self.needs_no_limits(limits)? {
            return Ok(None);
        }
        let needs = harness.needs.as_ref().ok_or_else(|| {
            let text = format!(
                "Huxflux doesn't know what {} needs to run with limits. Add `needs` to it in the settings of this \
                 machine, or let it run without limits.",
                harness.title
            );
            Error::conflict("limits_unavailable", text)
        })?;
        let harness = adapter(&self.setup, harness).await?;
        let hosts = needs.hosts.clone();
        let temporary = needs.temporary.clone();
        let mut extra = Extra { hosts, temporary, back: true, ..Extra::default() };
        let mut environment = harness.environment.clone();
        let program = self.let_read_programs(&harness, &mut extra, &mut environment).await?;
        let apart = needs.apart.as_ref().filter(|_| NEEDS_APART && account == Account::First);
        let private = self.setup.home.join("private").join(place.name);
        if let Account::Added(id) = account {
            let own = private.join(format!("{}-{id}", harness.name));
            environment.extend(self.setup.give_account(&harness, needs, (id, &own), &mut extra).await?);
        }
        for (folder, own) in needs.folders.iter().filter(|_| account == Account::First) {
            if apart.is_none_or(|apart| !apart.moved.contains(folder)) {
                self.own_folder(&mut extra, folder, own, &format!("{}/{}", place.name, harness.name)).await?;
            }
        }
        if let Some(apart) = apart {
            let own = private.join(&harness.name);
            let kept = keep_apart(needs, apart, &self.setup.user_home, &own).await?;
            extra.change.extend(kept.change);
            extra.protect.extend(kept.protect);
            extra.links.extend(kept.links);
            extra.on_mac = kept.on_mac;
            environment.extend(kept.environment);
        }
        if let Some(socket) = environment.get(SOCKET) {
            extra.sockets.push(socket.into());
            if let Some(hux) = &self.setup.hux {
                let at = self.setup.home.join("bin/hux");
                extra.instead.push(Instead { at, source: hux.program.clone(), change: false });
            }
        }
        let login = self.let_use_login(&harness, &mut extra, &mut environment).await?;
        extra.tools = tools.as_ref().map(|server| server.url.clone());
        let command = Command { program, arguments: harness.arguments, environment };
        let Some(ready) = self.restrict(limits, place, command, extra).await? else { return Ok(None) };
        let launch = Launch {
            program: ready.program.clone(),
            arguments: ready.arguments.clone(),
            environment: ready.environment.clone(),
        };
        let tools = tools.map(|server| {
            let url = ready.tools_url.clone().unwrap_or_default();
            ToolServer { url, ..server }
        });
        Ok(Some(Limited { launch, tools, keep: ready, login }))
    }

    /// Returns the real path of its program.
    async fn let_read_programs(
        &self,
        harness: &Harness,
        extra: &mut Extra,
        environment: &mut BTreeMap<String, String>,
    ) -> Result<String> {
        for program in
            [Some(&harness.program), harness.uses.as_ref().and_then(|uses| environment.get(&uses.variable))]
                .into_iter()
                .flatten()
        {
            extra.read.extend(program_folder(program, &self.setup.user_home).await);
        }
        // Not the link to it, because that can't be seen inside.
        if let Some(uses) = &harness.uses
            && let Some(agent) = environment.get_mut(&uses.variable)
            && let Ok(real) = fs::canonicalize(&agent).await
        {
            *agent = real.to_string_lossy().into_owned();
        }
        let program = fs::canonicalize(&harness.program).await;
        let program =
            program.map_or_else(|_| harness.program.clone(), |real| real.to_string_lossy().into_owned());
        // Scripts look for their interpreter there.
        for name in ["node", "bun"] {
            if let Some(found) =
                self.setup.path.iter().map(|folder| folder.join(name)).find(|path| path.is_file())
            {
                extra.read.extend(program_folder(&found.to_string_lossy(), &self.setup.user_home).await);
                if let Some(folder) = fs::canonicalize(&found).await?.parent() {
                    let path = environment.entry("PATH".into()).or_default();
                    *path = format!("{path}:{}", folder.display());
                }
            }
        }
        Ok(program)
    }

    /// One of the harness's folders in the user's home. Nobody here opens what is in it.
    async fn own_folder(&self, extra: &mut Extra, folder: &str, own: &OwnFolder, name: &str) -> Result<()> {
        let at = self.setup.user_home.join(folder);
        // Without it, the user has not signed in yet, and the harness says so.
        let Ok(real) = fs::canonicalize(&at).await else { return Ok(()) };
        extra.change.push(real.clone());
        if real != at {
            extra.links.push((at, real.clone()));
        }
        let mine = self.setup.home.join("private").join(name).join(folder);
        for entry in &own.private {
            let source = Protected::named(&mine, entry);
            source.make().await?;
            extra.instead.push(Instead { at: real.join(trimmed(entry)), source: source.path, change: true });
        }
        extra.protect.extend(own.protect.iter().map(|entry| Protected::named(&real, entry)));
        let mut entries = fs::read_dir(&real).await?;
        while let Some(entry) = entries.next_entry().await? {
            let found = entry.file_name().to_string_lossy().into_owned();
            let is_listed = own.changes.iter().chain(&own.private).any(|listed| fits(listed, &found));
            if !is_listed {
                extra.protect.push(Protected { path: entry.path(), content: Some(""), matters: false });
            }
        }
        Ok(())
    }

    /// Its entries in the Keychain, which is closed otherwise. The program asks through a socket of its own, and can't
    /// choose which ones these are.
    async fn let_use_login(
        &self,
        harness: &Harness,
        extra: &mut Extra,
        environment: &mut BTreeMap<String, String>,
    ) -> Result<Option<Socket>> {
        let setup = &self.setup;
        let (Some(program), Some(hux), Some(entries)) = (&setup.keychain, &setup.hux, &harness.keychain)
        else {
            return Ok(None);
        };
        let asked = environment.get(&entries.folder).map(String::as_str);
        let real = harness.environment.get(&entries.folder).map(String::as_str);
        let names = entries.names(asked, real);
        let Some(keychain) = Keychain::open(program, &setup.user_home, names).await? else { return Ok(None) };
        let (socket, at) = Socket::to_keychain(&setup.home, keychain, environment)?;
        extra.sockets.push(at);
        extra.instead.push(Instead { at: stand_in(&setup.home), source: hux.program.clone(), change: false });
        Ok(Some(socket))
    }
}

fn trimmed(entry: &str) -> String {
    entry.trim_end_matches('/').to_owned()
}

fn fits(listed: &str, name: &str) -> bool {
    match listed.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => trimmed(listed) == name,
    }
}
