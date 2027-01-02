# updates

Finds new versions of Huxflux, changes the hub to one, and has the machines follow. Agents go on.

**Owns:** what the user chose, what was found, and what the user asked for. The table starts with `updates`.

**Public surface**

| Item | What it does |
|---|---|
| `change_updates`, `install_update`, `cancel_update` | What the user can do |
| `state` | Everything about versions, for clients |
| `Updates`, `Ways` | What goes on now, and what the program around the hub gives |
| `UpdatesService` | Looks, downloads, and asks for the change |
| `routes` | Everything under `/v1/updates` |

**Events:** `updates.changed`, about `updates`.

## How a change goes

1. The hub downloads the version and checks it.
2. It asks the process that started it, which stops the hub and copies the database. Agents go on with their runner.
3. The new hub starts. If it works for 10 seconds, it stays. Otherwise the old one starts again with the copy, and there is a report about the crash.
4. Machines with an older version are asked to follow. Each does so once no agent works there.

Steps 2 and 3 are in `crates/cli/src/cli_switch.rs`, and the part of a machine is in `crates/runner/src/runner_updates.rs`.

## What clients hear

`updates.changed` comes when something was found, for each step, and when it is clear how an update went. That is about 10 seconds after the new hub started. The step `starting` is there for half a second before the hub goes away.

## Rules

- **Only the user installs or changes the settings.** Agents and bots never can.
- **Stable versions come by themselves, others only when the user says so.** By itself, the hub waits until no agent works, but at most a day after the release.
- **Programs that agents or the user left running are spared,** unless the user asked for the update at once. Then those of agents with limits end when their machine follows. Others go on.
- **The user gets only what they saw.** If a newer version is found before the hub changed, what they asked for ends. Taking it back also stops a download.
- **A version that failed isn't tried again by itself.**
- **The copy is only used if the new version changed the tables.** Otherwise what was saved during the 10 seconds is kept.
- **A machine gets the hub's version, never a newer one,** and checks the signature itself.
- **A hub that was installed in another way** still says what is available, and can't install it.

## Tests

`tests/` uses real downloads and plays the machines. Whole updates with real processes are in `crates/cli/tests/updates.rs`.
