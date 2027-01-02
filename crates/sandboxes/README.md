# sandboxes

Machines that the hub makes for agents, as described in [008](../../plans/008-access-and-sandboxes.md). Only what the user puts in is in there.

**Owns:** the user's sandboxes and what they should be. Tables start with `sandboxes`.

**Public surface**

| Item | What it does |
|---|---|
| `SandboxKind`, `Kinds`, `Blueprint`, `Found` | The standard for every way to make one, on this computer or at a cloud service. [`docker`](../docker) is the first. |
| `Abilities` | What a kind can hold and what it can't |
| `Surroundings`, `Door`, `WayHome` | What sandboxes elsewhere need from the hub: a way to reach it, somewhere for unsaved work, and whether anything still happens in one |
| `create_sandbox`, `run_sandbox`, `remove_sandbox`, `keep_unknown`, `set_pause`, `wake_sandbox` | What the user wants. Agents can't do any of it. |
| `note_user` | The user sent work to this machine, so a paused one gets its full time when it wakes |
| `SandboxesService` | Makes it so |
| `check_fits`, `reach_on` | Whether an agent may work on this machine, and what it can really reach there |
| `sandboxes`, `is_sandbox`, `unknown_sandboxes` | Reads |
| `admitted_machines` | Whose runners the hub lets through its relay |

**API:** `/v1/sandboxes`, for clients only. **Events:** `sandbox.created`, `sandbox.changed`, `sandbox.checked`, `sandbox.ending`, `sandbox.ended`, `sandbox.paused`, `sandbox.waking`, `sandbox.awake`, `sandbox.leaving`, `sandbox.removing`, `sandbox.removed`, `sandbox.unknown`, `sandbox.unwanted`.

## How it works

- **A sandbox is a machine.** A runner in it connects to the hub like any other, with a token that only it gets. At a cloud service, it first exchanges a code for it that works once. Agents, files and terminals need nothing special.
- **Commands only save what is wanted.** The service compares that with what is there: after a change, every 30 seconds, and when the hub starts. So a crash on either side repairs itself.
- **Nothing costs money without the user seeing it.** The record is there before the service is asked for anything, and it stays until the service no longer lists the sandbox. So a crash or a lost answer at any moment is noticed at the next look: what nobody wants is deleted, and what was made already isn't made twice.
- **What this hub doesn't know, it doesn't delete.** A hub that was restored from an old copy finds newer sandboxes with its mark, and they can hold work. They are listed as `unknown`, and "Needs you" asks. Only what the user deleted here before goes without a question, because a service can list it for a while.
- **If the list can't be read, nothing is started or deleted,** and the user sees that something may still cost money. The same if the plugin that made one is off.
- **One at a cloud service always has an end.** It is set at the user's start, before the service is asked, and only the user moves it on. The service gets it too, so it holds if the hub is away. `sandbox.ending` comes ten minutes before, and "Needs you" offers more time. If it vanishes earlier, it is made again, but gets no more time.
- **A delete deletes everything at once.** Nothing is saved, and nothing holds it up. `GET /v1/workspaces/{id}/unsaved` says before what would be lost.
- **Work isn't lost if nobody asked for it.** Before a sandbox ends that keeps no files, its unfinished work is saved to the hub, never to a branch. If its service keeps files but says only after a stop whether that worked, the hub has a copy until then. [`workspaces`](../workspaces/README.md) keeps the files.
- **The user can change both,** for all sandboxes with `PUT /v1/sandboxes/saving` and for one with `PUT /v1/sandboxes/{id}/saving`: `on_delete` saves before a delete too, and `on_loss` turned off never saves.
- **What can't be saved keeps the sandbox,** if it should be saved. `at_risk` says why, and "Needs you" too. The user can then delete it with `discard_work`. Only the end of its time isn't moved by this, so ten minutes before, the service tries whether saving will work and says what is at risk.
- **Nobody can look into a stopped one.** So `is_saved` remembers whether something was left in it. If so, or if it ended by itself, a delete that should save first asks the user to start it, or to discard what is in it.
- **What a kind can't hold is refused** before one is made, and again if the profile changes. `cannot` in the list says it in plain words.
- **It has one access for all who work in it:** limited by a profile, or full, which is the whole internet and nothing in the user's own network. An agent that may reach less than the sandbox can't work there. One with full access can, and gets what the sandbox has. This is checked when it is made and at every turn. Folders don't count, because none of the user's are in it.
- **A changed profile applies at once,** without ending what runs. Only names of new credentials appear at the next start.
- **When limits can't be applied, nothing can be reached.** Without its profile, a sandbox is stopped. It never gets another one instead.
- **Credentials never get in.** The hub's proxy adds them. The runner inside is refused if it asks for one, except for a secret that the user gave for programs to read.
- What the user gives everyone, or all who work in this sandbox, is added while it runs. If its kind can't add it from outside, it is left out. What is deleted or taken back is gone at once, and its connections end. Programs that already run may not trust the new connections to such hosts until they are started again.

**What is lost**

| | Lost | Back from |
|---|---|---|
| Pause or stop, the service keeps files | Programs that ran | The service |
| Pause or stop, it keeps none, or a snapshot failed | Also ignored files, such as installed packages, and the harness's own session. The conversation is read again. | The hub |
| It ended without a warning, and nothing was kept | Also all files since the last save or push | The hub and the repository |
| A delete | All files that weren't pushed, unless `on_delete` is on | The repository |

The conversation, with what every tool returned, is always on the hub. `POST /v1/agents/{id}/continue` goes on with it elsewhere.

## Paused while nothing happens

Only at a cloud service (`can_pause` in the list of kinds). One on your own computer costs nothing.

- **After ten quiet minutes, the hub stops it and its files stay.** If the service keeps none, the unfinished work is saved to the hub before. If that fails, or the user turned `on_loss` off, it isn't paused. The user can choose another time for each sandbox with `PUT /v1/sandboxes/{id}/pause`, or `null` for never. Less than ten isn't possible, because the runner keeps the program of an idle agent that long.
- **Quiet means:** no turn that has started, no command that waits for its runner, no use of its files, terminals or browser by the user, and no program that still runs. The runner asks the operating system for the last one. If anything isn't known, it isn't paused. So what an agent left running keeps it awake and costs money, up to the end that the user set.
- **An agent that waits for the user's answer keeps it awake,** until it is answered or the time is over. The question lives in the agent's program and would be lost with it.
- **`paused` isn't the end, a failure or the user's own stop.** So "Needs you" says nothing about it, and what the user stopped never wakes by itself.
- **Any work for it wakes it:** a message, whoever sent it, a new agent, or the user who opens a terminal, a file or the browser. Nobody has to know that it was paused. An app that was left open doesn't wake it, and neither does what nobody waits for, such as a new name.
- **The work waits in the queue for the new runner,** and comes once. The old runner gets nothing from the moment of the pause, even if it can't be stopped or the hub restarts in between. Both checks happen in one transaction with the pause, so a message that comes just before prevents it.
- **If the service could not keep the files,** `at_risk` says so and "Needs you" too, and it goes on with those that it has. Its agents go on with the work that the hub copied before the stop. A stop that failed is asked for again until it works, also when the sandbox has ended, because the service can still be saving its files.
- **While it starts, its stage is `waking`.** If that fails, `problem` says why, it is tried again less and less often, and the work stays in the queue.
- **A sandbox that starts empty gets its work back** from the hub, and its agents get their whole conversation, which costs tokens to read. An agent that already began something in the new one is left alone.
- **Paused time costs none of its time.** If the user wakes it, it gets its full time again. If anything else does, it gets what it had left. So agents alone can't keep it awake for ever, and the user's limit on the cost holds.

## Adding a kind

Implement `SandboxKind` and give it to the hub. Every call can come twice, and `list` also has to name those that the hub forgot. `start` must hold the limits from outside, because nothing inside can be trusted to.

## What it doesn't do

- An agent in a sandbox can read the token of its sandbox, because it runs as the same user. With it, it can speak for this machine, but for no other.
- A sandbox that is made elsewhere by hand isn't known here, and neither is one in another account after the user changed the key. Its end still counts.
- What is in an unknown sandbox can't be saved from here, because its runner has no token that this hub knows.
- There is no limit on processor time, memory or disk.
