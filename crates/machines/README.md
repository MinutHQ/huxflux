# machines

Runners: pairing, their connection, and the commands and events that travel over it. The protocol is described in [004](../../plans/004-protocols.md#runner-protocol).

**Owns:** machines and their tokens, pairing codes, unfinished commands, and how far each runner's events have been saved. Tables start with `machines`.

**Public surface**

| Item | What it does |
|---|---|
| `create_pairing_code`, `pair_machine` | Add a machine with a code that works once, for ten minutes |
| `remove_machine` | Ends its connection and its token |
| `send_command` | Queues a command in the same transaction as the change that needs it |
| `serve_runner` | Serves one connection until it ends, whichever side opened it |
| `Listener` | How a later feature reacts to runners, in the transaction that marks the message as received |
| `disconnect_all` | Call it when the hub starts |
| `machines`, `authenticate` | Reads |

**Events:** `machine.paired`, `machine.connected`, `machine.disconnected`, `machine.removed`, `machine.command_queued`, `machine.event_skipped`.

**Not here yet:** the WebSocket itself and limiting pairing attempts, which come with the hub's API, and cloud sandboxes. Leases are checked by `agents`, which owns where an agent runs.
