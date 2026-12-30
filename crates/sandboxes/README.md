# sandboxes

Machines that the hub makes for agents, as described in [008](../../plans/008-access-and-sandboxes.md). Only what the user puts in is in there.

**Owns:** the user's sandboxes and what they should be. Tables start with `sandboxes`.

**Public surface**

| Item | What it does |
|---|---|
| `SandboxKind`, `Kinds`, `Blueprint`, `Found` | The standard for every way to make one. [`docker`](../docker) is the first. |
| `create_sandbox`, `run_sandbox`, `remove_sandbox` | What the user wants. Agents can't do any of it. |
| `SandboxesService` | Makes it so |
| `check_fits` | Whether an agent may work on this machine |
| `sandboxes`, `is_sandbox` | Reads |

**API:** `/v1/sandboxes`, for clients only. **Events:** `sandbox.created`, `sandbox.changed`, `sandbox.checked`, `sandbox.removed`.

## How it works

- **A sandbox is a machine.** A runner in it connects to the hub like any other, with a token that only it gets. Agents, files and terminals need nothing special.
- **Commands only save what is wanted.** The service compares that with what is there: after a change, every 30 seconds, and when the hub starts. So a crash on either side repairs itself.
- **It has one profile for all who work in it.** An agent that may reach less than the sandbox can't work there. This is checked when it is made and at every turn. Folders don't count, because none of the user's are in it.
- **A changed profile applies at once,** without ending what runs. Only names of new credentials appear at the next start.
- **When limits can't be applied, nothing can be reached.** Without its profile, a sandbox is stopped. It never gets another one instead.
- **Credentials never get in.** The hub's proxy adds them. The runner inside is refused if it asks for one.

## Adding a kind

Implement `SandboxKind` and give it to the hub. Every call can come twice, and `list` also has to name those that the hub forgot. `start` must hold the limits from outside, because nothing inside can be trusted to.

## What it doesn't do

- An agent in a sandbox can read the token of its sandbox, because it runs as the same user. With it, it can speak for this machine, but for no other.
- There is no limit on processor time, memory or disk.
