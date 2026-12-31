# Plugins

Installs plugins and runs each as a program of its own. To write one, read the [guide](./GUIDE.md).

**Owns:** `plugin.toml`, what the user approved, the plugins' files, keys and programs, and the protocol with them.

**API:** `/v1/plugins`. Everything here is for the user only. An agent can't install, approve or change a plugin.

**Events** about `plugin:<id>`: `plugin.changed`, `plugin.removed`.

## How it works

- **Installing copies the plugin** from a folder or `.tar.gz` into the hub's home. Later changes to the original don't run.
- **Nothing runs before the user approves it.** An update is used at once if it comes from the same place and asks for no more than before. Otherwise it waits, and the old version goes on.
- **A plugin reaches only what it asked for:** its own files, one folder to write in, and the listed folders and places on the network. Without a way to limit it, it doesn't start. The program that starts the hub gives the `Limits`.
- **A code host's address can be the user's own,** if the plugin allows it. That is what the user approves, what the plugin may reach and what decides whether two plugins do the same. Only such a place may be in the user's own network.
- **A key goes to one code host only.** Another address, from the user or an update, deletes the plugin's keys.
- **One task keeps each program running.** It waits longer after each failure and gives up after ten within ten minutes. The user then sees why.
- **Requests fail in three ways:** refused by the plugin, not done because it isn't running, or lost. After a lost one nobody knows whether it was done, and the answer says so.
- **Tools go through the hub's own,** see [`tools`](../tools/README.md): the same policy, questions and token budget.

## Traps

- `revision` changes with everything that needs a new start. What a program reports about an older one is ignored.
- Two versions never run at once, because they share a data folder.
