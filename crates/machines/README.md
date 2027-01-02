# machines

Runners: pairing, their connection, and the commands and events that travel over it. The protocol is described in [004](../../plans/004-protocols.md#runner-protocol).

**Owns:** machines, their tokens and the agents installed on them, the names of their accounts, which ways to limit agents work there, unfinished commands, and how far each runner's events have been saved. Tables start with `machines`.

**Public surface**

| Item | What it does |
|---|---|
| `pair_machine` | Adds a machine with a code from `access` |
| `rename_machine`, `machine_name` | What people call it. A sandbox has the name of its machine. |
| `remove_machine` | Ends its connection and its token |
| `send_command` | Queues a command in the same transaction as the change that needs it |
| `withdraw_command` | Takes one back that no runner should get any more, because its place is gone |
| `offer_harnesses` | Tells every machine which coding agents plugins add, if it doesn't know |
| `serve_runner` | Serves one connection until it ends, whichever side opened it |
| `Live` | Asks a connected machine something while somebody waits, such as what is in a folder. Never saved or repeated, and fails if the machine is away. Also remembers when the user last used each machine by hand. |
| `Listener` | How a later feature reacts to runners, in the transaction that marks the message as received |
| `put_to_sleep` | Commands for it wait until a new runner has come, because the hub is about to stop it |
| `disconnect_all` | Call it when the hub starts |
| `routes`, `open_routes`, `runner_routes` | The API, and the WebSocket for runners |
| `check_access` | Whether a machine can give an agent this access. The error says what is missing. |
| `accounts`, `accounts_of`, `check_account` | The accounts of the harnesses on a machine. Those that were added have an ID, and the one that was already there is `first`. |
| `add_account`, `rename_account`, `remove_account` | What the user does with them |
| `hide_browser_warning` | The user has seen what is weaker about a browser on a Mac |
| `default_account`, `set_default_account` | Which one a new agent gets: that of its project, else its repository, else the machine, else `first` |
| `harness_title` | What people call a harness, whichever machine has it |
| `machines`, `authenticate`, `waiting_work` | Reads |

**Events:** `machine.paired`, `machine.renamed`, `machine.connected`, `machine.disconnected`, `machine.removed`, `machine.asleep`, `machine.harnesses_changed`, `machine.access_changed`, `machine.chrome_changed`, `machine.browser_warning_hidden`, `machine.accounts_changed`, `machine.command_queued`, `machine.event_skipped`.

## Accounts

- **The hub knows only a name and an ID,** never a login or an email address. Whether the user is signed in shows when an agent starts.
- To add one, name it, and then sign in with `POST /v1/machines/{id}/sign-in` of [workbench](../workbench).
- Removing one signs out first. If the harness can't do that by itself, the answer is `no_sign_out`: sign out in its terminal, or keep the login with `keep_login=true`. Its folder stays on the machine.
- An agent of a removed account doesn't get another one. Its next turn fails with `account_removed` until the user chooses.
- The first one can be renamed but not removed. It is called "Main" until then.

**Not here yet:** cloud sandboxes.
