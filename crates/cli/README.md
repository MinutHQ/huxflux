# cli

The `huxflux` program, and [`hux`](../hux), which is only for agents. Keep both in one folder.

| Command | What it does |
|---|---|
| `huxflux` | Starts the hub and a runner on this computer, and starts them again if they fail |
| `huxflux hub` | Only the hub |
| `huxflux runner --hub <URL> --code <code>` | Only the runner. The code is needed the first time. |
| `huxflux service install`, `remove`, `status` | Runs it [in the background](#in-the-background), and starts it with the computer |
| `huxflux install`, `huxflux uninstall` | [Sets Huxflux up](#installing) on this computer, or repairs and updates it, and takes it off again |
| `huxflux pair machine`, `huxflux pair client` | Prints a code that adds a machine or an app |
| `huxflux import` | Shows what would come here from the earlier version of Huxflux on this computer. With `--yes`, it [imports](../importer/README.md) that. |
| `huxflux forget-secrets` | For when `hub.key` is lost. Deletes the saved [passwords and keys](../store/README.md#secrets), and nothing else. |
| `huxflux diagnose [file]` | Saves one file with what is known about [crashes](#crashes) on this computer, also without a running hub. It says what is in the file. |
| `huxflux openapi` | Prints the description of the API |

## Installing

```
curl -fsSL https://github.com/MinutHQ/huxflux/releases/download/server-stable/install.sh | sh
```

[`install.sh`](install.sh) downloads one program, and that one does the rest with `huxflux install`. It needs no Node and no administrator.

- **It shows what it found:** coding agents, Git, GitHub's command line, and an earlier Huxflux. It can't know whether an agent is signed in.
- **It asks one question:** whether to start with the computer. Without a terminal it asks nothing and starts it. `--yes` and `--no-start` decide before, and `--beta` takes beta versions.
- **It adds the command `huxflux`** as a link in `~/.local/bin`. If the terminal doesn't look there, its profile gets one marked line. Another program with that name is never replaced.
- **A phone gets a QR code** if the hub has a [relay](../relay/README.md). An app on this computer needs nothing: it reads `hub/address` and `hub/local-token`.
- **Running it again repairs and updates.** An update goes through the hub, as [below](#updates), so it can go back. That needs a hub that runs.
- **Nothing is used that the makers didn't sign.** The script checks the hash, and the program the signature.
- **`huxflux uninstall` asks whether to delete the data too,** and keeps it otherwise. `--keep-data` and `--delete-data` decide before. In the folder for data it deletes only what Huxflux made. Sandboxes in Docker or the cloud stay, so delete them in the app first.

A new version comes from the workflow "Release new server" on GitHub, which somebody has to start by hand. Write what is new into `release-notes.json` first, as `[{ "title": "…", "text": "…" }]`.

## Settings

Arguments go before environment variables, and those before `settings.json` in the home folder, `~/.huxflux`. This is the only crate that reads the environment, once at the start.

```json
{
  "listen": "127.0.0.1:4380",
  "programs": { "claude": "/opt/claude" },
  "harnesses": [],
  "files": { "max_file_mb": 256, "max_total_gb": 20 }
}
```

`browser` and `browser_driver` are explained in [pages](../pages/README.md#what-has-to-be-installed).

## In the background

`huxflux service install` sets up a service of the user, without administrator rights: a launchd agent on a Mac, and a systemd user service on Linux. Other systems say that it isn't built for them.

- **When it runs.** On a Mac from signing in to signing out. On Linux too, unless the user allowed services to go on after that (`loginctl enable-linger`). The command says which of the two applies, and never changes it.
- **After a crash it starts again,** about ten seconds later. It doesn't if something stopped it properly.
- **The same programs are found as in the terminal.** A service gets a much shorter `PATH`, so `install` saves that of the terminal and adds the usual folders, such as Homebrew's. Run it again when `PATH` changes. Nothing else of the environment is saved except for `LANG`, because keys can be in there. A coding agent that needs a variable for its key has to get it in another way.
- **The service starts the program as the user named it,** and doesn't follow a link. So the link can lead to another version later.
- **The log** is `logs/huxflux.log` in the home folder, and `huxflux.earlier.log` before that. Each has at most 10 MB, and only the user can read them.
- **Each home folder has a service of its own,** so a second one for trying something doesn't replace the first. None has the name that the earlier version of Huxflux used.
- **`install` stops a service that runs already,** and refuses if something else has its address. `remove` leaves all data. What agents without limits left running goes on, as when Huxflux ends in a terminal.

The tests use the real launchd on GitHub's Macs. On Linux they use a small stand-in for `systemctl`, and nobody has tried a real systemd yet, except that it accepts the file.

## Updates

[updates](../updates/README.md) says what happens when. This program does the change, because it starts the hub and the runner.

- **Only an installed version updates itself:** one in `programs/versions` in the home folder, which `programs/current` leads to. One that you built, or that a package manager installed, says so.
- **The old version comes back by itself** if the new one doesn't get ready, or ends within 10 seconds after that. Also if the computer was turned off in between.
- **When agents are idle, the main program goes on as the new version,** with the same process id, so a service sees no end.
- **A runner on another computer does the same.** Its new version is the one to start next time only after it reached the hub.
- **Your own versions:** `"updates": { "from": "https://example.com/huxflux/", "key": "<public key of minisign>" }` in `settings.json`. [releases](../releases/README.md) says what has to be there.

## Crashes

**Nothing is ever sent to the makers of Huxflux, and there is no setting for it.**

- **Each crash leaves a report** in `crashes` in the home folder. The main program writes those of the hub and the runner. One that was alone, such as the main program itself, is noticed at its next start, because its mark is still there. [blackbox](../blackbox/README.md) says what a report has and what is taken out.
- **No crash:** a stop with Ctrl+C or a signal, a closed terminal, signing out, a restart of the computer, and `service remove`. On a Mac, a program that runs without a terminal and without `nohup` can still look like one that crashed when its session is closed.
- **The hub says that it is running again,** through what the user set up under [notifications](../notifications/README.md).
- **If the hub can't start five times within an hour,** the main program tells the user once. For that, the hub keeps `alarm.sealed` with its own key `alarm.key` in its folder up to date. So it also works when the database or its key is what is broken. In a terminal it only says so there.
- **The runner in a sandbox isn't watched,** because sandboxes are paused and ended from outside.
- **Where the log is:** `logs/huxflux.log`, or `logs/hub.log` and `logs/runner.log` for one that was started alone, also in a terminal.

## Rules

- **The hub and the runner are separate processes,** so agents continue while the hub restarts.
- **No process stays behind.** Both stop when their standard input closes, also if the main process was killed.
- **The runner never gives up on the hub.** It tries again after 0.1 seconds at first and 30 seconds at most.
- **A machine's token goes only to the hub it came from,** and the token for this computer never leaves it.

## Tests

`tests/restarts.rs` kills real processes in the middle of a turn. `tests/budgets.rs` measures the performance budgets and is run by hand:

```
cargo test --release -p huxflux-cli --test all -- budgets --ignored --nocapture
```
