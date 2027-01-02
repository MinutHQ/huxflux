# 002 — Server rewrite: architecture and code structure

Status: draft for review. No server code is written until this is agreed.
Read with [003 — Projects and terminology](./003-projects-and-terminology.md) and [004 — Protocols](./004-protocols.md).

## Decisions already made

- The server is rewritten in Rust, in this repository. The licence does not change.
- Clean break: a new API with no compatibility layer, plus a one-time importer for existing data.
- One user, many machines, including cloud sandboxes on the user's own accounts. Every record has an owner, so teams can be added later.

## What we are fixing

Measured in `apps/server/src` on 2026-12-28, tests excluded. Dependencies include type-only imports.

| Finding | Cause |
|---|---|
| 9 of 18 domains are in one dependency cycle (`agent-runner`, `agents`, `automations`, `git`, `pull-requests`, `repos`, `settings`, `tasks`, `ws`) | Boundaries are lint rules about folders. Nothing checks direction. |
| 23 route files import the database, although the rules forbid it | The database is a global that anything can import. |
| About 65 module-level mutable variables, maps and sets | State has no owner, so nobody knows who cleans it up. |
| 21 files sit loose at the root, such as `shutdown.ts`, `askStore.ts`, `system-routes.ts` | There is no rule for where cross-cutting code goes. |

`shutdown.ts` shows all four at once. It imports from four domains, queries the database, kills processes, handles signals and keeps its own globals. Every new background feature has to remember to edit it.

**The principle for the rewrite: if a rule matters, the compiler or CI enforces it.** A rule that exists only in a document will be broken.

## Processes

```
Clients ──HTTP + events──▶ Hub ──plugin protocol──▶ Plugins
                            │
                      runner protocol
                            │
              ┌─────────────┼──────────────┐
           Runner        Runner         Runner
          (laptop)        (VM)      (cloud sandbox)
              │
     Claude Code, Codex, …
```

- **Hub:** the only owner of durable state. It decides, schedules and serves the API. It never starts an agent process or touches a checkout.
- **Runner:** owns agent processes, checkouts and terminals on one machine. It makes no product decisions. It keeps working while the hub is away and delivers what it buffered on reconnect.
- **Plugins:** separate processes that can be killed without harming the hub, and that reach only what the user approved.

On a single machine, `huxflux` starts the hub and a runner as two processes. Restarting or updating the hub does not touch running agents. A runner updates only when its agents are idle.

## Repository layout

```
crates/
  commonartifacts/   The artifact protocol. Uses no other crate here. See 007.
  kernel/            IDs, clock, error type, Service trait and supervisor
  protocol/          Public wire types. No logic. Source of OpenAPI, JSON Schema and the TS client.
  store/             SQLite connection, single writer, event log, migration runner
  web/               What HTTP endpoints share: errors, reads, commands that can be repeated
  policy/            Permissions, grants, budgets, approvals
  access/            Pairing codes, clients and their tokens
  tools/             What agents can do in Huxflux, over MCP
  plugins/           Plugin processes and their capabilities
  machines/          Runners, sandboxes, enrolment
  workspaces/        Repositories and checkouts, as the hub sees them
  agents/            Agents, conversations, turns
  usage/             Tokens, cost and usage limits, as far as harnesses report them
  sites/             Where an agent may act as the user, in the user's Chrome. See 009.
  workbench/         Files, terminals and the agent's browser, for the user
  previews/          Servers in workspaces, shown in the user's browser
  artifacts/         Things agents make for people, stored or live. See 005.
  editing/           People and agents change an artifact at the same time. See 012.
  pulls/             Pull requests, reviews and checks, for any code host
  github/            GitHub, following the code host standard. Only the hub knows it.
  tasks/             Tasks, dependencies, gates
  projects/          Projects, membership, leader wake-ups
  connections/       Outside agents and services: A2A, requests, triggers
  exchange/          Artifacts exchanged with other systems. See 007.
  hub/               Wiring only: builds features, mounts routes, lists services
  vcs/               The standard for version control, and plain folders. Used by the runner.
  git/               Git, following that standard
  documents/         Merges what several people change in one document. Knows no hub, people or files.
  live/              Shows a screen to clients and says who controls it: browsers now, simulators later
  computer/          Lets an app see which machine is the computer it runs on
  watcher/           Says which files changed. Knows nothing about version control.
  harness/           Runs coding agents over ACP. Which ones there are is data. Used by the runner.
  sandbox/           Limits what a program can reach. See 008.
  pages/             The browser that agents test with. See 009.
  chrome/            A tab in the user's own Chrome, with our extension for it. See 009.
  processes/         What runs because of Huxflux, and where it listens
  runner/            Runner process
  cli/               The `huxflux` binary
  example/           A hub with made-up work and scripted agents, and example data for apps. Never shipped.
  testkit/           Fake harness, fake runner, temporary store. Dev-dependency only.
apps/server/         Today's server. Fixes only. Deleted at cutover.
```

### Why one crate per feature

Rust modules in one crate may depend on each other in circles, which is how we got here. **Crates cannot.** A circular dependency does not compile, so direction is guaranteed. Private items are also really private: another feature cannot reach a crate's SQL or internals.

A crate may depend only on crates to its left:

```
commonartifacts ← kernel ← documents ← protocol ← releases ← store ← web ← policy ← access ← plugins ← machines ← workspaces ← agents ← workbench ← previews ← artifacts ← editing ← pulls ← tasks ← projects ← connections ← exchange ← importer ← updates ← github ← hub
```

`runner`, `harness`, `vcs`, `git`, `watcher` and `live` depend on `kernel` and `protocol` and in part on each other, never on a feature or on `store`. A CI check compares each `Cargo.toml` with this list, so adding an edge is a visible decision.

When a lower feature must cause something in a higher one, it publishes an event. `agents` does not know that projects exist. `projects` listens for "turn finished" and wakes the leader.

Rules that keep the split useful:

- All crates sit directly under `crates/`, with no grouping folders.
- A crate is created when it is built, never empty in advance.
- A feature gets its own crate only if it owns data and has its own rules. Otherwise it goes inside an existing one.
- After step 1 we review the split and measure build times. Crates that always change together are merged.

### Imports between features

| Rule | Enforced by |
|---|---|
| Import only from crates to the left in the order above | `cargo xtask` |
| Import from the crate root: `use huxflux_agents::start_turn;`. Modules in a feature are private and `lib.rs` lists what is public. | Compiler, and `cargo xtask` rejects `pub mod` |
| Commands, queries, types and events may be public. The store, SQL and table names may not. | `cargo xtask` for the store, review for the rest |
| Name a product, such as Git, only in its adapter and in the runner's list of built-in systems. Tests may. | `cargo xtask` |
| Don't pass on another feature's items with `pub use`. Import them from their owner. | `cargo xtask` |
| Every event is a variant of its feature's `…Event` enum, and the hub lists that enum for the description of the API. So apps know what comes. | `cargo xtask` |
| No `use something::*` | Clippy |
| IDs come from `kernel` and public message types from `protocol`, so two features can share them without depending on each other | Review |

**When one action spans two features,** the feature to the right calls the other's command and passes its open transaction, so both changes are saved or neither is:

```rust
use huxflux_agents::create_agent;

let agent = create_agent(tx, caller, new_agent)?;
```

**When a feature must cause something to its right,** it publishes an event and does not know who listens.

**Queries never join another feature's tables.** Ask the owner through its public query, which accepts a list of IDs so that a list page doesn't cause one query per row.

Inside a crate, use `crate::tasks_store`. Tests may depend on any crate.

### The shape of a feature

Every feature crate looks the same, so a contributor who knows one knows all.

```
crates/tasks/
  Cargo.toml
  README.md              What it owns, its public surface, the events it emits
  migrations/            Only this feature's tables
  src/
    lib.rs               Public surface. Nothing else is reachable from outside.
    tasks_model.rs       Types and rules. Pure: no database, clock or async.
    tasks_queries.rs     Reads, through tasks_store.rs
    tasks_store.rs       The only file with SQL
    tasks_reactions.rs   What it does when other features' events arrive
    tasks_http.rs        Request → command → response
    tasks_mcp.rs         The same commands as agent tools
    commands/            One file per action: create.rs, assign.rs, complete.rs
  tests/                 Through the public surface, on a real SQLite file
```

A command always follows the same steps:

1. Load what it needs through the feature's store file.
2. Ask `policy` whether the caller may do this.
3. Call a pure function in the model file that returns the changes, or an error.
4. Save the changes and their events in one transaction.

HTTP, agent tools and plugins all call the same command. **An agent cannot reach a path that skips the permission check, because there isn't one.**

### Comments

Most code needs none. A comment gives what the code can't: a reason, a trap, or a rule callers must follow. It never repeats a name or describes the next line. `cargo xtask` rejects more than three comment lines in a row, dividers and commented-out code. Vale rejects comments over 40 words and filler words, and suggests removing narration and history. Whether a comment repeats the code is checked in review.

### Naming

- **Files in a feature start with its name:** `tasks_store.rs`, not `store.rs`, so a file is recognisable in search results, tabs and errors. Rust module names cannot contain hyphens, hence the underscore. The exceptions are `lib.rs`, which Cargo expects, and files in `commands/`, which the folder already describes.
- Name files after what they own or do: `assign.rs`, not `helpers.rs`. No `utils`, `common`, `misc` or `types` files.
- Nothing sits loose at a crate root except `lib.rs` or `main.rs` and the files listed above.
- If something doesn't fit a feature, that is a design question, not a reason for a new root file.

## Replacing `shutdown.ts`: owned lifecycles

There is no shutdown module. Whatever starts something also stops it.

Every long-running part implements one trait:

```rust
#[async_trait]
pub trait Service: Send + 'static {
    fn name(&self) -> &'static str;
    /// Runs until `stop` fires, then cleans up its own resources and returns.
    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()>;
}
```

The hub's `main` only lists them, in dependency order:

```rust
Supervisor::new(grace)
    .with(store)
    .with(machines)
    .with(plugins)
    .with(api)
    .run(stop_signal())
    .await
```

- Services stop in reverse order, so the store is still open while the others finish.
- Each service has its own time limit. One that hangs is abandoned and named in the log, and the rest still stop cleanly.
- If a service fails or panics, the others stop cleanly and the process exits with that error.
- Adding a background feature means adding one line. No other file learns how to clean it up.

A prototype of this supervisor passes tests for ordering, a hung service, a failure and a panic.

The same idea applies to state. There are no global variables: each service owns its state and receives what it needs as arguments. Tests can therefore run several hubs side by side.

## Data

SQLite, with one writer.

- **Tables hold current state.** Every change also adds a numbered event to an event log in the same transaction. State and events cannot disagree, and we avoid rebuilding state from old events.
- **All writes go through one task that groups them into batches.** In a synthetic test, batching cut a Node version of the event-saving loop from about 50 s to 5.4 s for 500,000 events.
- **Reads** use separate connections and never wait for the writer.
- **Text being streamed is added piece by piece,** as new rows, so a long text doesn't make each piece slower. Pieces that wait together are joined into one.
- **Each feature owns its tables.** Another feature's data is read through its public queries. This replaces today's `agents` table, whose columns include pull requests, tasks, monitoring and a proxy setting.
- **Old events are pruned.** A client that asks for a pruned event is told to reload.

## Concurrency

- **Runner:** one task per agent owns that agent's process and state. Nothing else touches it, so it needs no locks, and a failure stays with that agent.
- **Hub:** requests run in parallel, and only the writer is serial.
- **Every queue has a maximum size.** A slow client is disconnected and catches up from its last event, rather than growing the hub's memory. A slow writer slows the runner down.
- **An idle agent costs a database row** and a watch on its workspace's line. It has no process or timer.

## Performance budgets

These are targets, not measurements. Step 1 has to prove them on 4 cores and CI tracks them afterwards.

| Budget | Target |
|---|---|
| Agents streaming at once on one hub | 200 |
| Runner event to client, 99th percentile | under 100 ms |
| Hub memory at that load | under 150 MB |
| Hub start to first request served | under 300 ms |
| Events lost across a hub restart | 0 |

An untuned Rust test of the bare loop saved about 75,000 events per second from 200 simulated agents, using 22 MB. The real hub does more work per event.

## Enforced quality rules

| Rule | Enforced by |
|---|---|
| Features cannot form cycles or reach internals | Compiler |
| Only allowed dependencies between crates | CI check on `Cargo.toml` |
| No `unsafe`, `unwrap` or `panic!` outside tests | Workspace lints |
| No blocking calls or unbounded queues | Clippy disallowed-methods list |
| SQL only in `<feature>_store.rs`, or `<feature>_<part>_store.rs` when that gets too long, and in `migrations/` | CI check |
| Public protocol changes are deliberate | CI compares the generated schema with the committed one |
| Dependency licences and known vulnerabilities | `cargo deny` |
| Wordy comments | Vale, with our own rules in `.vale/Huxflux/` |

## Testing

- **Rules** in the model file: fast unit tests with no setup, covering every state and every event in it. `cargo xtask` rejects a model file without tests.
- **Commands:** each has an integration test through the feature's public surface, on real SQLite. `cargo xtask` rejects `commands/assign.rs` without `tests/assign.rs`.
- **Git and files:** real repositories and a real file system in a temporary folder. Never a stand-in for Git.
- **GitHub and other services:** a local HTTP server that replays recorded responses, including rate limits, errors and slow or repeated replies.
- **Whole system:** a real hub and runner with a fake harness that replays recorded sessions.
- **Failure tests:** kill the hub or runner at chosen moments, then check that nothing is lost or done twice.
- **Order tests:** generate random sequences of events, such as message, stop, crash, finish and reconnect, and check rules that must always hold.
- **Conformance suites** for runners and plugins, published so that others can test theirs.

Tests control the clock and wait for a condition. They never sleep for a fixed time. A bug fix starts with a test that fails without it.

### Keeping them fast

| When | What runs | Target on 4 cores |
|---|---|---|
| While working on a feature | That crate | 10 seconds, with the build |
| Before a push | Everything | 30 seconds after a small change |
| Pull request | Everything, and all other checks | 3 minutes |
| Every night | Many more random orders, planted bugs, performance budgets, macOS | No limit |

- **One test program per crate.** Linking many small programs takes longer than running them.
- **Tests from all crates run at the same time,** with [nextest](https://nexte.st). Each has its own folder, database and port, so none waits for another.
- **Dependencies are optimised, our own code isn't.** SQLite then runs fast, and our code still builds fast.
- **Most tests cover rules,** which need no setup. A test with real processes is for what only processes can show.
- **Random orders use few seeds on a pull request** and many at night. A seed that fails becomes a test of its own.
- **A test is reported as slow after 10 seconds** and stopped after 30.
- **A test that fails now and then is a bug.** It isn't repeated until it passes.

## Areas that must not repeat today's bugs

File watching, Git, GitHub, "is it working?" and message queueing have been unreliable from the start. On 2026-12-28 we wrote six tests for behaviour a user would expect from today's server, and all six failed:

| Expected | What happens today | Cause |
|---|---|---|
| A turn started just after Stop is still known as running | The server forgets it 5 seconds later | A leftover timer identifies the agent, not the turn |
| A queued message is sent when the current turn ends | It waits forever if the queue did not start that turn | Only the queue's own turns continue the queue |
| Changes appear while an agent is writing files | Nothing appears until writing pauses | The delay restarts on every change, with no maximum |
| `a/b.txt` and `a-b.txt` both show as changed | One is missing | Both get the same database ID |
| The agent is told when its fix fails the same check again | It is told only the first time | Only the outcome is compared, not which commit it was for |
| A review comment is delivered again after a failure | It is lost | It is marked as seen before it is delivered |

They share three causes: the same fact kept in several places, important state kept only in memory, and actions marked as done before they are. Each design below removes the cause, and each row above becomes a test in the new server.

### One reliable way to know each thing

- **Each fact has one source of truth.** Version control knows a workspace's line and what was published. The code host knows pull requests, reviews and checks. The runner knows whether an agent is working. None of them is guessed from chat text or from the commands an agent runs.
- **A signal only means "read it again".** Every signal leads to the same function, which reads the current state. A repeated, late or reordered signal does no harm.
- **No timer repairs what a signal should have done.** Where signals can be lost, the loss itself must be noticed, such as the OS reporting dropped file events.
- **A backup needs a reason that lies outside Huxflux,** and there is one: a rare check of code hosts that send webhooks, because GitHub doesn't resend one that failed to arrive. What it finds is recorded as a fault, not silently fixed.
- **Tests run with that backup off.** They cover lost connections, repeated and reordered signals, and restarts at the worst moment.

### Is it working?

- The state of a turn is one value: `queued`, `starting`, `working`, `waiting_for_user`, `stopping`, or ended as `finished`, `failed` or `stopped`.
- An agent is working if it has a turn that has not ended. This is always derived, never saved as a second flag, and no client works it out for itself.
- One pure function decides every change: current state and event in, new state out. Impossible changes are errors, not ignored.
- Every message from a runner names the turn, so a late message or timer about an old turn cannot affect a new one.
- A runner that disconnects does not mean "stopped". The agent is shown as unreachable until the runner reports what is running.

### Queued messages

- A message is saved before the client is told it was accepted. A restart cannot lose it.
- Its state is `waiting`, `delivered`, `cancelled` or `failed`, and it stays `waiting` until the runner confirms it.
- If a turn fails before the agent received the message that started it, that message is `failed` and is not tried again. Other messages stay in the queue, and the next one starts a new turn.
- When a turn ends, for any reason and whoever started it, the same transaction starts the next one if messages are waiting.
- Order is kept per agent, and a repeated send with the same key is accepted once.

### Changed files

**What it costs today,** measured on Linux with 50,000 source files, 60,000 files in `node_modules` and 400 changed files:

| | Today | New design |
|---|---|---|
| OS watches for one workspace | 123,218, close to this machine's limit of 128,402 for all programs | 2,566 folders to watch |
| Starting the watcher | The server stops for 1.2 s, and uses 271 MB | Off the main threads |
| Git's part of a refresh after one file changes | 75 ms, a scan of everything | 14 ms, that file only |
| 20 workspaces refreshing at once | 559 ms | Limited to a few at a time |

The last column shows measured counts and Git commands, not a finished watcher. macOS watches a whole tree with one stream, so its watch count is not a problem there. The full scan is the same everywhere.

**Watching** (`watcher` crate, runs on the runner, knows nothing about Git):

- On Linux it watches folders, not files, and never enters ignored folders. On macOS and Windows it uses one recursive watch per workspace and drops ignored paths immediately.
- What is ignored comes from the version control adapter, not from a fixed list of names. Today a tracked folder called `build` is never noticed.
- A new folder is read once after its watch starts, because files may have appeared before it.
- A workspace's files are watched only while a client shows it. The client names it in `show` on its event stream. Otherwise the list is read when a client asks.
- **Its line is always watched,** also for idle workers and in the user's own folder. The adapter names the few files that say what the line is and what was published. For Git that is one small file and a folder per workspace, so a rename or switch is seen whoever made it.
- While the system has no current line for a moment, such as during a rebase, the last one stays, marked with what is going on.

**Refreshing:**

- Only the changed paths are read again. Everything is read at the start, when the base, branch or ignore rules change, when the OS reports lost events, or when very many paths changed.
- It refreshes after a short pause, and at least every second while changes continue.
- One refresh runs per workspace at a time and a few per machine. Requests made meanwhile are combined.
- Tests compare the list with a full read after every step. The running server doesn't repeat full reads on a timer.
- **A failed read is an error, never an empty list.** The last known list stays, marked as out of date. Today an error looks like "no changes".
- If the OS runs out of watches, watching isn't possible. The workspace is then read every few seconds, and the user is told how to raise the limit.
- Clients get what changed, not the whole list each time. A file is identified by its path.

**Budgets,** checked in CI on a generated repository of this size: a change is shown within 500 ms, 20 watched workspaces stay under 100 MB, and nothing blocks the runner for more than 10 ms.

### Version control

Git is the first of several. The `vcs` crate defines the standard and `git` implements it. The rest of the system uses only the standard.

| Ours | Git | Others |
|---|---|---|
| **Workspace** | Worktree | Jujutsu workspace, Mercurial share, a copied folder |
| **Revision** | Commit | Opaque text. Never parsed, compared or shortened outside the adapter. |
| **Base** | Merge base with the start branch | What the work is compared with |
| **Line** | Branch | Bookmark, topic, or nothing |
| **Change** | Added, edited, deleted, renamed or conflicted path, with line counts | The same |

```
detect(folder)                          → is this ours?
describe()                              → name, words to show, capabilities
download(address, folder) / fetch(repository)
create_workspace / use_folder / remove_workspace
state(workspace)                        → revision, base, clean or not
current_line(workspace)                 → line, and what keeps the work away from it for a moment
line_files(workspace)                   → the files that change when the line does
changes(workspace, base, paths?)        → changed files. Without paths: all of them
diff(workspace, base, path) / read(revision, path)
ignored(paths)
published(workspace)                    → commits, remote address, and line if there is one
save(workspace, name)                   → keeps the files as they are now
restore(workspace, saved, keep_as)      → keeps the current ones, then changes them back
copy_workspace(from, saved, to, line)  → a new workspace with the same commits, base and files
merge(workspace, revision, into)        → merged, or conflicts by path
commit(workspace, message)              → everything that isn't ignored, as one revision
publish(workspace)                      → sends the line, never over the work of others
unsaved(workspace)                      → what would be lost with this copy
pack(workspace, unsaved, file)          → puts that into one file
bring_back(to, new, moment, files)      → a new workspace with that work, never over the work of others
```

- **Capabilities, not names:** `lines`, `download`, `commit`, `publish`, `merge` and `save`. No code outside an adapter asks "is this Git?".
- **What is missing limits what is possible, and the user is told.** Without `merge`, a project can have only one worker changing files. Without `publish`, there are no pull requests.
- **A worker can also work directly in the user's own folder,** if the user chooses that. It uses the branch and changes that are there, only one worker at a time can do it, and the folder is never deleted. Workers started by an agent always get their own workspace. A sandbox has no such folder.
- **A plain folder is supported too,** with no history: changes are compared with a snapshot taken when the workspace was created. This suits work that isn't code.
- **Git and plain folders are built first,** because two very different adapters show whether the standard is neutral. Jujutsu is next. All pass one shared test suite.
- Built-in adapters are Rust code inside the runner, for speed. Others can be plugins that run next to the runner.
- **An address does not say which system it is for.** Git is used unless the repository names another one, which `workspaces` will save when a second downloadable system is added.
- The first part of the standard is built: everything up to `changes`, and the line. The rest is added together with the feature that uses it.
- Every operation has a time limit. Operations that change a workspace run one at a time in it.
- The Git adapter reads machine-readable output separated by NUL characters, so unusual file names are safe.
- Version control and code host are separate: Git works with any code host or none.

### Code hosts and pull requests

The rules below live in `pulls` and apply to every code host. The standard itself is in [004](./004-protocols.md#code-hosts).

- What was seen and what was delivered are saved, so a restart neither repeats nor skips anything.
- Something is marked delivered only after the agent's message is saved, in the same transaction.
- A check result belongs to a commit. The same failure on a new commit is news.
- "Rate limited" and "not allowed" are different errors. The first waits, the second tells the user.

**Finding a worker's pull requests.** Agents open them however they like, such as with `gh`. Huxflux neither blocks that nor offers a tool of its own.

- The runner sees that something was published and tells the hub what: the commits, the remote address, and the line if there is one.
- The hub asks the code host that the address belongs to, right away and a few times shortly after.
- Pull requests are matched by published commits and by every line the worker published, not only its current one. This covers renamed branches, forks, several pull requests, a new one after a closed one, and Jujutsu work without a bookmark.
- An old pull request is not matched only because its branch had the same name.
- The user can link one by hand, for a repository Huxflux doesn't know or one without the worker's commits.

**Asking the code host.** These rules are the same for every host and live in the hub.

| Situation | How often, to be tuned |
|---|---|
| Just published | Right away, then a few quick follow-ups |
| Checks are running | About every 30 seconds, slower if they take long |
| Open, waiting for review | Every few minutes |
| Quiet for hours | Rarely |
| Merged or closed, or nothing published | Not at all |
| Opened in an app | Right away, unless it was just read |
| Webhooks work | Only the rare check described above |

- **One request per repository,** never one per worker or line. The hub matches the answer to workers itself, and reads details only for what changed.
- **Unchanged answers are free where the host allows it.** GitHub doesn't count them against its main limit.
- **Background reading has a budget:** at most about 20% of the host's limit, which the user's other tools share, and less when little is left. What the user asks for goes first.
- **One queue per account, one request at a time.** If the host says wait, only that account waits. Apps show the last known state and its age.
- **Tested with a fake host that counts requests:** 100 workers over a simulated day stay within the budget, and work continues correctly after a limit.

## Packaging

One `huxflux` binary contains the hub, runner and CLI. It is published for macOS (Apple silicon and Intel), Linux (x64 and arm64) and through the existing npm package, so `npm install` keeps working. The desktop app bundles the same binary.

## Build order

Agreed on 2026-12-30. Each step is usable by itself, with tests and an API.

| Step | What |
|---|---|
| 1. **Foundation** (done) | One agent runs end to end, with a queue and live updates, and survives a hub restart |
| 2. **Permissions** (done) | Rules, approvals, tools for agents, and the model, effort and permission mode of each agent |
| 3. **Fast tests** | See [Testing](#testing). It comes first because every later step waits for them. |

Then three tracks at the same time, so that projects come as early as possible:

| Track | In this order |
|---|---|
| **Projects** | Changed files and merging, tasks and the board, a leader and workers, repository choice, links to tickets |
| **Conversations** | `hux`, files in messages, names, control of a conversation: change harness, copy a chat, go back to an earlier point |
| **Pull requests** | Every line and pull request of a worker, with checks and reviews. GitHub first, with polling that stays within its limit. |

Projects need nothing from the other two tracks. They meet when a project publishes its result.

| Later | What |
|---|---|
| **Away from the computer** | "Needs you", phone notifications, remote access through a [relay](../crates/remote/README.md) |
| **Safe places to run** | Restricted process, credentials set up once, local sandbox with Docker. See [008](./008-access-and-sandboxes.md). |
| **Working in a workspace** | File browser, terminal, running processes with their ports, setup script, app preview, buttons to commit, push and open a pull request |
| **Tokens** | Tokens per turn with the part from the cache, sums and usage limits. What is possible depends on the harness, see [usage](../crates/usage/README.md). |
| **Browser control** | Agents test in a browser on their machine, which every client can watch. The user can also give one worker a tab in their own Chrome, where it asks for each site. See [009](./009-browser-control.md). |
| **Artifacts** | Documents, web pages, comments and evidence for tasks. See [artifacts](../crates/artifacts/README.md). |
| **Extension** | Plugins (server part built: tools, harnesses, notifications, code hosts), more code hosts, microVMs, cloud sandboxes, live artifacts, outside agents, Slack, agents that review pull requests |
| **Cutover** | [Importer](../crates/importer/README.md) (server part and `huxflux import` built), mobile port. Then `apps/server` is deleted. |
| **Automation** | Schedules and triggers |

"Needs you", remote access and control of a conversation are core, not plugins.

- **At a usage limit the user is asked:** change harness, or wait. If they wait, the message stays queued and the worker continues by itself when the limit resets. The time comes from the harness. If it gives none, the user is told and continues by hand. If the limit is reached again after waiting, the user is asked again.
- **Going back never loses work.** The state before it is saved first, so it can be undone. Ignored files are left alone. Commits and branches stay, because others may have them. The user chooses whether the files go back too. The files are kept at the start of every turn, on the machine and outside the repository. The conversation as it was becomes a version that can be opened again.
- **A copy of a chat is a new worker.** It has the conversation until any point, its own workspace and, if the user wants, the files of that moment. It doesn't get the task, the queue or permissions that the user wrote to the original. It never writes into the original's session.
- **The relay can't read anything.** Traffic is encrypted between the app and the hub, also when the app is a [page in a browser](../crates/remote/README.md#a-browser). The official one is hosted like today's proxy, and like there, people sign in with Google or another OpenID Connect provider and reach only their own hubs. Anyone can host their own, and a private network such as Tailscale works without one.
- **Each device is paired once** with the link or QR code of the hub. Signing in to the relay never gives access to a hub. After pairing, the user picks the hub by its name. Decided, because otherwise whoever runs the relay or the identity provider could pretend to be the user or the hub.
- **Maybe later: approve a new device on one that is already paired.** Both show a short code, and the user compares them. The relay sits in between, so with six digits it could try a million keys until its codes match. So both devices must first send a commitment, a hash of their key and a random number, and show the code only after both have opened it. The relay then has a single guess.
- **`apps/proxy` stays as it is** for today's server, and is deleted with it.
- **The hub manages [notifications](./004-protocols.md#notifications),** also for phones. Their text is encrypted for the device.

**Clients:** native apps for Mac, Linux, iOS and Android, see [010](./010-apps-and-sdk.md). Huxflux in a normal browser and on Windows are left out for now, and the hub doesn't bundle the web app as today's server does. Its API serves any client, and [relay-client](../packages/relay-client/README.md) already connects web pages, so it can come back when it is needed.
- **Files are shown, not edited, for now.** An editor would need a rule for a file that an agent changes at the same moment. Proposal: save only if the file is still the version that was opened, and otherwise show both.
- **A setup script belongs to the repository and is written by the user.** It has the agent's limits. The user chooses whether the first message waits for it. A failed setup is shown and doesn't stop the agent, which can often repair it.
- **The user commits, pushes and opens pull requests with buttons.** Agents get no tool for it and use their own programs. A commit takes everything that isn't ignored. It uses the user's name and sign-in for Git. The repository's `pre-commit` hooks run first, with the access of the agent and never more, because it can have written them. The user can leave them out. A push never replaces the work of others.
- **What runs is read from the system,** not from what programs print. See [processes](../crates/processes/README.md).
- **App preview works on the user's computer, in its network, and on the user's devices anywhere through the relay.** See [below](#app-preview).
- **A terminal belongs to the user but has the agent's limits.** An agent can leave a script that does more when it runs outside of them. The user can choose a terminal without limits each time.

**Not carried over:** Headroom, Wrapped, server icon generation and feedback. Voice belongs in the apps.

### App preview

A page that an agent wrote runs in the user's browser, so it is treated like a stranger's page. The details and what apps must do are in [previews](../crates/previews/README.md).

- **Its own origin, always.** Each preview has a listener of its own, never a path under the app's. Otherwise the page could read the app's storage and call the hub as the user. On the hub's computer it also has a random name under `.localhost`, because browsers share cookies between ports.
- **Nothing of the hub reaches it.** Opening a preview gives a link that works once and sets a cookie for only that address. The cookie, the hub's tokens and headers about the way are removed before a request reaches the program.
- **Through the runner, always.** The hub asks for a connection as one of its live questions, and reads and writes it in parts. So it is the same for another machine, Docker and a cloud sandbox, and nothing new listens there. A part waits for everything else that the runner has to say.
- **A way into the closed network.** A program with limits has no network of its own computer. `hux` already runs in there and connects to the port that the user chose, as it does for the agent's browser.
- **A port is not enough.** Another program could take it. The machine checks for every connection that whoever listens was started by the same agent or terminal.
- **The user opens a port.** Apps can offer those that programs listen on, but none opens by itself. It closes with the workspace, and when the hub restarts.
- **Another device in the network** can use it only if the user opens it for the network. Then it listens at one private address, without encryption.

- **Away from home, the app opens a port on its own device** and carries each connection through its encrypted connection to the hub. Any browser or web view there works, and the relay sees only sizes and times. A web address at the relay's domain would be simpler for browsers, but whoever controls the domain could get a certificate for it and read everything. [`viewer`](../crates/viewer/README.md) is the app's side, for the SDK.
- **That connection speaks HTTP/2 too,** so chats, events and previews share it. Each has its own room, and a slow one can't take that of the others.

A web page as an app can't open a port, so it can't show previews away from home.

### Token efficiency without a compression proxy

Headroom changed what was sent to the model. Huxflux never does that. It saves tokens by adding little and keeping the cache working, see [what we add to a conversation](./004-protocols.md#what-we-add-to-a-conversation).

- Tests check the size of our tool definitions, and that a conversation starts with nothing else and stays the same.
- Tokens per turn are recorded where the harness reports them.
- A copied chat keeps the same start where the harness supports it, so the cache can be reused.
- An image over 3.75 MB is sent as a link to the file, because models refuse larger ones.

The repository rules in `CLAUDE.md` gain a Rust section in step 1, together with the checks that enforce it.

## Open risks

- **MCP Events is in beta** and may still break. We isolate it in one module, and nothing before the extension step depends on it.
- **Reaching sandboxes from a laptop behind a home network.** The runner protocol lets either side start the connection. The runner tests both.
- **We depend on adapters made by others** for Claude Code, Codex and Pi. Their versions are exact, the first two are run by the ACP project, and any of them can be replaced by changing one entry.
- **Two servers in one repository until cutover.** `apps/server` gets fixes only, so nothing is built twice.
