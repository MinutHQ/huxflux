# machines

Runners: pairing, their connection, and the commands and events that travel over it. The protocol is described in [004](../../plans/004-protocols.md#runner-protocol).

**Owns:** machines, their tokens and the agents installed on them, which ways to limit agents work there, unfinished commands, and how far each runner's events have been saved. Tables start with `machines`.

**Public surface**

| Item | What it does |
|---|---|
| `pair_machine` | Adds a machine with a code from `access` |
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
| `check_isolation` | Whether a machine can limit an agent that way. The error says what is missing. |
| `harness_title` | What people call a harness, whichever machine has it |
| `machines`, `authenticate`, `waiting_work` | Reads |

**Events:** `machine.paired`, `machine.connected`, `machine.disconnected`, `machine.removed`, `machine.asleep`, `machine.harnesses_changed`, `machine.isolation_changed`, `machine.command_queued`, `machine.event_skipped`.

**Not here yet:** cloud sandboxes.
