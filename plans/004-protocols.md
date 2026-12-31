# 004 — Protocols

Status: draft for review. Part of the server rewrite, see [002 — Architecture](./002-server-architecture.md). Terms are defined in [003](./003-projects-and-terminology.md).

We reuse a standard where one fits, and publish a small specification where none does.

| Connection | Protocol | Ours? |
|---|---|---|
| Client → hub | HTTP and JSON, described by OpenAPI | Standard format, our API |
| Hub → client | Server-Sent Events | Standard format, our events |
| Terminal ⇄ client | Server-Sent Events for output, requests for input. A WebSocket can't pass the relay. | Standard format |
| Our agents → hub | MCP | Standard |
| Outside agent or assistant → hub | MCP, to use Huxflux as a tool | Standard |
| Work that outlives one MCP call | MCP Tasks extension | Standard |
| Something happened, in either direction | MCP Events extension | Standard, in beta |
| Outside agent ⇄ our agents | A2A, to hand over work and talk about it | Standard |
| Runner ⇄ harness | ACP v1 over stdio | Standard, with one shared extension |
| Hub ⇄ runner | Runner protocol | Ours |
| Hub ⇄ plugin server part | Plugin protocol, JSON-RPC 2.0 over stdio | Ours, on a standard base |
| Artifacts, between any server and client | [Common Artifacts](./007-common-artifacts-protocol.md) (working name) | Ours, made to be used by others |
| App ⇄ artifact or plugin client part | [MCP Apps](https://github.com/modelcontextprotocol/ext-apps) messages to an isolated frame | Standard, with our additions |

All message types live in `crates/protocol`. OpenAPI, JSON Schema and the TypeScript client are generated from it.

**The official apps get no private API.** Anything the web app can do, any other client can do.

## Client API

### Commands and reads

```
POST   /v1/projects                     create
GET    /v1/projects/{id}
POST   /v1/projects/{id}/start
POST   /v1/projects/{id}/tasks
POST   /v1/agents
POST   /v1/agents/{id}/messages
POST   /v1/agents/{id}/stop
GET    /v1/agents/{id}/transcript?before={cursor}&limit=50
GET    /v1/agents/{id}/queue            messages that wait
GET    /v1/agents/{id}/questions
POST   /v1/questions/{id}/answer
POST   /v1/approvals/{id}/decide
GET    /v1/machines
POST   /v1/pairing-codes                for a machine or a client
```

What exists today is described in [openapi.json](../crates/hub/openapi.json).

- Actions that aren't simple edits are named (`/start`, `/stop`), instead of changing a status field.
- Every `POST` accepts an `Idempotency-Key`. A client that lost the reply can safely repeat the request.
- Long lists use cursors.
- Every read has the form `{ "seq": 184220, "data": … }`, where `seq` is the newest event it includes.
- IDs show their type: `prj_…`, `agt_…`, `tsk_…`.

Errors have one shape and a stable code:

```json
{
  "error": {
    "code": "policy_denied",
    "message": "This project doesn't allow merging to main.",
    "details": { "action": "merge_main", "level": "never" }
  }
}
```

### Events

One stream carries everything a client follows:

```
GET /v1/events?after=184220&topics=project,agent:agt_7f3
```

```
id: 184221
event: task.completed
data: {"at":"2026-12-28T20:14:03Z","topic":"task:tsk_41","actor":"agt_9c1","data":{"status":"done"}}
```

- **Numbered events** are saved. A client reconnects with the last number it saw and misses nothing.
- **Live events** have no number. They carry streamed text and progress, and may be dropped. The finished block always follows as a numbered event.
- **Starting up:** each read returns the event number it was accurate at. A client loads its data, then follows events from that number, with no gap in between.
- **Too far behind:** the hub sends `reset`, and the client reloads.
- **Unknown event types must be ignored,** so we can add events without breaking clients.

Clients read the stream with `fetch`, which can send the token in a header. Tokens never go in a URL.

### Access

Each client, agent, runner and plugin has its own token with its own permissions, and each can be revoked separately. A new device is paired with a short-lived code. An agent's token covers only itself, plus its project and role if it has one, and ends with the agent.

### Versions

`/v1` only gains optional fields, new endpoints and new events. Anything that breaks a client needs `/v2`. Before 1.0 we may still break `/v1`, and will say so in the release notes.

## Agent tools

The hub is an MCP server for its agents. Tools map directly to commands, and an agent sees only the ones its role allows.

| Who | Tools |
|---|---|
| Every worker | `list_tasks`, `save_task`, `publish_artifact`, `read_artifact`, `start_project` |
| Leader | also `get_project`, `start_worker`, `message_worker`, `stop_worker`, `merge`, `record_grant` |
| Where the user turned on a plugin | also that plugin's tools |

- **A tool's name and description tell the agent it exists.** No other instructions are added.
- **Starting other workers always means a project.** `start_project` makes the worker its leader.
- **Between workers there is no A2A.** An agent can only act through a tool, and the hub delivers the message.
- **Questions use the harness's own question tool.** Without one, the agent asks in its reply.
- **A task is the worker's first message,** and the hub sees progress itself, so neither needs a tool.
- **`list_tasks` and `save_task` are the same for every role.** The hub checks [what each agent may change](./003-projects-and-terminology.md#agents-manage-tasks). The list of tools then changes less when a worker gets a task or becomes a leader, which protects the cache.
- **Pull requests need no tool.** The agent uses what it knows, and the hub [finds them](./002-server-architecture.md#code-hosts-and-pull-requests). Apps have a button.
- **A login on the machine is outside our rules.** An agent that can use the user's `gh` can also merge with it. `merge` and its policy cover only merges through Huxflux. The app says so, and recommends branch protection.

- **Each time an agent's program starts, its machine makes a new token** and sends the hub only the hash. It reaches the program through its input, so it is in no command line, log or database.
- **A harness that can't use the tools** still works. The user sees a notice.
- **When the user has to approve something,** the tool says so at once instead of waiting. The user's answer reaches the agent as a message, and it calls the tool again.

This replaces today's `<huxflux:…>` tags in the agent's text, where a failed request disappears silently. A tool call always returns a result or an error the agent can act on.

### Tools as commands

Every agent tool is defined once and offered in two ways: over MCP, and as `hux` commands in the agent's shell. Plugin tools get both without extra work.

- **An agent gets one of the two,** so it never sees two ways to do one job. The user can choose per harness. MCP is the default where the harness supports it, commands elsewhere.
- **The same rules apply:** the agent's own key, the same permission checks and the same errors.
- **How it finds the commands:** one fixed line after the first message that its program gets. `hux` and `hux <tool> --help` explain the rest when needed. A skill would need files in the user's folders, so it comes only if tests show that the line isn't enough.
- **Output is short text,** with `--json` for scripts. Errors say what to do next.
- **An approval doesn't block the shell.** The command returns at once with exit code 3, so `&&` doesn't continue. `--json` has the ID. The agent is told when it is answered.
- **The key is never in the environment,** where anything the agent starts could leak it. `hux` talks to the runner on the same machine, which knows the agent.
- **The harness may ask before each shell command.** Where it can, Huxflux tells it that its own commands are allowed, since the hub already checks them.
- **To measure before choosing the default:** tokens and success rate of both, per harness.
- **It is a command of its own,** `hux`, not `huxflux`. `huxflux` only runs and manages the server: `hub`, `runner`, `pair`, `client`. People work with tasks and workers through the API, a client or MCP. A command line client for people would be a separate program, not planned now. `hux` has only the agent's tools, uses only the agent's key and never falls back to the user's login.
- It ships in the same download and version as the runner, which puts it on the agent's path. The user doesn't install it, and a sandbox image needs nothing else.

### Overlapping tools

For artifacts, the user chooses Huxflux's tools, the harness's own, or none. Huxflux's are the default, so an agent never sees two tools for one job. A harness entry says how to turn off its own ones. Claude and Gemini have a setting for this. Codex is still to be checked.

## What we add to a conversation

Tokens belong to the user, and the harness's prompt cache only works while the start of a conversation stays the same.

- **A message is sent exactly as the user wrote it.** A worker gets no instructions from Huxflux. A test compares everything an agent is given, in new and resumed conversations.
- **Definitions of the tools for every worker** stay below about 1,000 tokens together. A test checks it.
- **Nothing already sent is changed.** New information goes at the end.
- **Nothing that varies goes at the start:** no time, IDs, line or list of workers.
- **The list of tools stays the same during a conversation** where possible. Becoming a leader can cost one full read of the conversation in harnesses that load all tools at the start.
- **News for a leader is combined** into one message when something needs it. It never polls.
- **Tokens are shown per turn,** with the part that came from the cache, if the harness reports them. Pi doesn't, and Gemini doesn't for a turn that was stopped. See [usage](../crates/usage/README.md). Apps warn before a change of model, which makes the new one read everything again.
- **To measure with a real agent:** whether ending an idle program costs the cache when it is resumed. What we send is the same.

### Changing harness

A worker can change model, effort or harness from its next message. It keeps its conversation, workspace and files.

| Change | What happens |
|---|---|
| Model or effort | The session continues, if the harness supports it |
| Harness | A new session, which starts with a handover |
| Back to an earlier harness | Its old session continues, and is told what happened since |

- **The handover is the whole conversation,** word for word, with one line for each tool call. Their output is in a file the agent can open. There is no summary, so nothing is reinterpreted and no model is needed. In one long conversation we measured, tool calls were 87% of the text and messages 3.5%.
- **It has a maximum size,** about 60,000 tokens. Beyond that, the agent's oldest replies are only in the file. The user's messages always stay.
- **At a usage limit, Huxflux asks** before it changes harness. The user can turn on an automatic choice per worker or project.
- **What is lost:** the old harness's private reasoning, its own commands, skills and permission settings.

## Outside agents

Agents that live in other systems can work with Huxflux. The main example is general-purpose agents with many integrations, used by people who aren't developers. They keep their own runtime, users and integrations. Huxflux doesn't run them.

| They want to | They use | Example |
|---|---|---|
| Look something up or do one action | **MCP** | "Which projects are waiting for me?" |
| Hand over work that takes time and may raise questions | **A2A** | "Customers report that export fails. Please fix it." |

It works in both directions: our agents can use an outside agent's MCP tools, and hand work to it over A2A. A worker could ask such an agent to look up a customer case or tell a team that a fix is out.

### MCP for outside agents

The same MCP server and commands as for our own agents, with a different set of tools: list and read projects and workers, start a worker, send a message, read a result.

### MCP Tasks: work that takes a while

Starting a worker can take minutes or hours, so the call returns a handle instead of waiting. We use the official [Tasks extension](https://modelcontextprotocol.io/extensions/tasks/overview).

| MCP task | Huxflux |
|---|---|
| `working` | The worker or project is busy |
| `input_required` | An agent asked the caller a question. The answer arrives through `tasks/update`. |
| `completed`, `failed`, `cancelled` | The request ended, with its result or error |

- The handle is saved before we reply, so it survives a restart of either side.
- An MCP task and an A2A task are two views of the same record: one request to a worker or a leader. It is not a project **Task**, and the code calls it a *request* to avoid mixing them up.
- An approval that belongs to the hub's user is never sent to the caller as a question. The task stays `working` and says what it is waiting for.
- **Clients without this extension** get the request's ID at once, and a `get_request` tool to follow it.
- **As a client, too:** when a worker calls a slow tool on another MCP server, the hub follows the task. The worker's turn can end, and it is woken with the result.

### MCP Events: when something happens

We use the official [Events extension](https://modelcontextprotocol.io/extensions/events/overview) in both directions. It is in beta, so it sits behind one module and is pinned to a known version.

**Outwards:** outside agents subscribe to what happens here.

- Offered: `request.finished`, `request.needs_input`, `project.completed`, `project.blocked`, `message.sent`, `artifact.published`, `artifact.commented`, and for pull requests `opened`, `merged`, `closed`, `checks_passed` and `checks_failed`. This is a small, stable list, not our whole internal event stream.
- They come from the hub's event log, whose number is the resume position. A subscriber that was away catches up. If the events have been pruned, it is told that some were skipped.
- Access is checked when subscribing and again at each delivery.
- Our own apps keep using `/v1/events`, which carries everything.

**Inwards:** something happens elsewhere and wakes a worker. This is a **trigger**:

> When a customer case is tagged "bug" → start a worker in the app repository with this instruction.

- A trigger names the MCP server, the event with its filters, the instruction, and either a new worker, an existing one or a project's leader.
- **The user creates or approves every trigger.** The instruction comes from the user. The event's content is only information, like a tool result, and can't create a grant.
- Each trigger has its own policy, budget and maximum runs per hour. Events that arrive close together are delivered in one turn.
- Events may be delivered twice, so the hub ignores an event ID it has already handled for that trigger.

**Delivery:** we offer and accept all three modes in the extension. A hub on a laptop can't be reached from outside, so it polls or holds a stream open. Webhooks are for hubs with a public address, are signed, and are never sent to private network addresses.

### Which one to use

| Need | Use |
|---|---|
| One quick answer or action | MCP tool |
| Start work and come back for the result | MCP Tasks |
| Be told when something happens that you didn't start | MCP Events |
| Hand work to an agent and discuss it over several rounds | A2A |

### A2A

The hub implements A2A 1.0 as both server and client, using its HTTP and JSON form.

| A2A | Huxflux |
|---|---|
| Agent Card | What this hub offers. The public card is minimal. Projects and skills appear only after signing in. |
| Context | One worker, or a project's leader, and its conversation |
| Task | One request in that conversation |
| `INPUT_REQUIRED` | The agent asked the caller a question |
| `AUTH_REQUIRED` | The hub's user must approve something first |
| Artifact | The result: a summary, a pull request link or a file |

- A finished A2A task can't be reopened. A follow-up is a new task in the same context, so it reaches the same worker with its history.
- The caller can follow a stream of updates or be notified at an address it registered. The hub sends only to addresses on that connection's approved list.
- Repeated messages with the same message ID are carried out once.

The server side is built, like MCP with Tasks and Events for outside agents ([connections](../crates/connections)). Triggers and our agents as clients are not.

### Reaching a hub at home

An outside agent needs an address that it can open with an ordinary client. The relay gives each hub a name such as `4f0c….hubs.example.com`, and still reads nothing. It works like Tailscale Funnel.

1. The hub connects out to its relay, as for apps. It opens no port.
2. The outside agent opens an ordinary HTTPS connection to the name. The relay reads only the name at its start, which every client sends in the open. Then it passes the bytes on untouched.
3. The encryption ends at the hub, which has the certificate and its key.

- **Names are random and stay with the hub.** Certificates are listed publicly, so a chosen name would tell everybody. The name comes from the hub's secret at this relay. So nobody else can get it, the relay saves nothing, and it is never given out again. Choosing another relay makes a new one.
- **The hub gets its certificate by itself** with ACME and the challenge TLS-ALPN-01. It is part of the TLS connection to port 443, so it passes the relay like everything else. The user chooses the issuer, which is Let's Encrypt if they don't.
- **It renews after two thirds of a certificate's life.** A hub that was away does it when it is back. Failures wait longer each time, also across restarts, because issuers limit them.
- **Only what is for outside agents answers there:** `/mcp`, `/a2a/*` and the agent card. All but the card need the key of a connection, checked before anything else is read. Nothing of `/v1` is there.
- **Off until the user turns it on,** and off again with another relay.
- **Strangers get their own limits,** for each hub and each network address, so they can't take the room of apps.
- **It needs port 443 without anything in front that ends HTTPS.** One port can serve both: the relay passes connections for every other name on to whatever provides HTTPS for its own address.
- **What the relay's operator could still do:** they control the domain, so they could get a certificate of their own for a hub's name and stand in between. They can't do it unseen, because it would be listed publicly. How to notice it is in [remote](../crates/remote/README.md#a-web-address-for-outside-agents).

An own HTTPS address in front of the hub keeps working too ([guide](../crates/connections/GUIDE.md)).

- **Not:** a relay that ends the encryption for outside agents. It could read their work and use their keys without anybody noticing.
- **Not any more:** a connector for Node that the other system runs beside its agents. With a web address, it has to install nothing.

### Trust

- **Each outside agent is a connection the user approves,** with its own token, policy, budget and list of repositories. It can be revoked on its own.
- **An outside agent is never the user.** Its messages are marked with who sent them, and can never create a grant, even if they say "the user approved this".
- **Its text is treated as information, not instructions with the user's authority.** It may ask for work. What the worker may do is still decided by policy.
- **Plain answers for non-developers.** Results returned over A2A lead with a short summary of what changed for the user, with technical details as a separate artifact.
- **No endless loops.** Each request carries a hop count, and the hub refuses requests that have passed between agents too many times. This only covers agents that pass the count on, so the budget is the final limit.

## Runner protocol

JSON messages over one WebSocket. **Either side may open it:** a runner on a VM calls the hub, while a hub on a laptop calls a runner inside a sandbox. After the first exchange both cases are identical.

```
runner → hub   hello       protocol version, buffer ID, newest event, capabilities
hub → runner   welcome     last event received
hub → runner   command     id, kind, content
runner → hub   event       sequence number, kind, content, command it answers
hub → runner   ack         events saved up to this number
hub → runner   ask         id, kind, content of a question that somebody waits for
runner → hub   answer      id, content or failure
both           ping / pong
```

Commands: `prepare_workspace`, `start_turn`, `send_input`, `answer`, `stop_turn`, `run_gates`, `merge`, `diff`, `remove_workspace`.

Questions: `list_folder`, `read_file`, `find_files`, and to open, list, read, write, resize and close terminals. They are never saved or sent again, and fail if the machine is away.

- **Nothing is lost.** The runner writes events to disk and keeps them until the hub confirms they are saved.
- **Nothing is done twice.** Commands have IDs, and are sent again after every reconnect until the runner reports `command.done` or `command.failed`. The runner remembers a command until the hub has acknowledged that report. The hub saves what an event causes and its number together, so an event sent twice counts once.
- **Only one machine runs a turn.** Every message about a turn names it, and a turn belongs to one machine. If an agent moves, its old turn has ended, so late messages about it are refused and that copy is stopped.
- **Reconnecting is a comparison.** The runner's first event lists the turns that are really running. It comes in order with the other events, so "the end hasn't arrived yet" can't be mistaken for "it died". The hub ends turns that are gone and stops turns it doesn't know.
- **The newest connection wins.** If a machine connects twice, messages from the older connection are refused.
- **One bad event doesn't block the rest.** An event the hub can't accept is skipped and recorded. If the hub itself fails, the event is kept and sent again.
- **Disk is limited.** If a long disconnection fills the buffer, the runner pauses its agents. Nothing is dropped.
- **Text is sent in pieces** that are added to an entry. Pieces that wait together are joined.

## Harnesses

Every harness is a program that speaks **ACP v1** over its input and output, whether it is built in, added by the user or part of a plugin. The runner has one ACP client and knows nothing about any particular harness.

A harness is a small entry of data. Only the name, title and program are required.

```json
{
  "name": "claude", "title": "Claude",
  "install": "curl -fsSL https://claude.ai/install.sh | bash", "sign_in": "claude auth login",
  "uses": { "program": "claude", "variable": "CLAUDE_CODE_EXECUTABLE" },
  "program": "npx", "arguments": ["--yes", "@agentclientprotocol/claude-agent-acp@0.120.1"]
}
```

| Harness | How it speaks ACP | Needs on the machine |
|---|---|---|
| **Claude** | The ACP project's adapter, which uses the Agent SDK | `claude` |
| **Codex** | The ACP project's adapter, which uses the Codex app server | `codex` |
| **Pi** | `pi-acp`, made by a third party | `pi` |
| **Antigravity** | Built in: `agy acp` | `agy` |
| **Gemini** | Built in: `gemini --acp` | `gemini` |

- **Nothing is bundled.** The runner looks for these programs on its machine or sandbox and offers what it finds. The user can set the path of one it misses. An adapter is downloaded when its agent is first used, without the agent's own copy.
- **"Set up" installs a missing agent.** It runs the official command in a terminal the user can see, followed by the agent's own sign-in. Nothing is installed without that click.
- **In a sandbox,** the agents the user chose are installed when the sandbox is created.
- **More agents come from the [ACP registry](https://github.com/agentclientprotocol/registry).** The user picks one, and it becomes an entry like the built-in ones.
- **The machine's sign-in is used,** so a subscription works and no API key is needed. Huxflux never reads, copies or stores that sign-in. Sandboxes share one, see [008](./008-access-and-sandboxes.md#credentials-set-up-once). If the agent isn't signed in, the app shows the command and can open a terminal for it, also in a sandbox.
- **Claude subscriptions:** Anthropic [allows](https://code.claude.com/docs/en/legal-and-compliance) people to sign in to an unmodified Claude Code with their own plan, but tells products built on the Agent SDK to use API keys unless approved. We ask Anthropic before release. If the answer is no, only this entry changes.
- **To add one,** add an entry to the settings, or put them in a plugin. An agent that doesn't speak ACP needs a small program that translates. No Rust is needed for either.
- **Versions are exact,** so an adapter's new release can't change behaviour until we have tested it.
- **What a harness can do** is read from its answers. Nothing checks its name.
- **Models, effort and permission modes** are settings that the harness lists itself. Huxflux keeps no list of models. The user chooses them per agent, and every turn starts with what was chosen or fails. A leader can choose the model and effort of its workers, within what the user allows, but no agent can choose a permission mode. See [003](./003-projects-and-terminology.md#what-workers-run-on).
- **One addition to ACP:** a message for the running turn uses `_session/steering`, which the adapters for Claude, Codex and Pi already share. Without it, the message waits for the next turn.
- **Idle programs are ended** and the conversation is resumed when the next message arrives. Not while something that the agent started still runs. An idle Claude session takes about 250 MB and Pi about 140 MB, so 200 of them would not fit on most machines.
- **ACP v2** is in [preview](https://agentclientprotocol.com/announcements/acp-v2-preview) and is adopted once stable. The adapters for Claude and Codex already speak both.
- **ACP is not used between hub and runner:** its [only defined transport is stdio](https://agentclientprotocol.com/protocol/v2/transports), and it has no concept of machines, leases or replay.

## Plugins

A plugin is one package with one manifest. It has a **server part**, and may also have a **client part**:

| Part | What it is | Where it runs |
|---|---|---|
| **Server** | A program in any language | Next to the hub, or next to the runner for a harness |
| **Client** (optional) | A small web interface | Inside the web, desktop or mobile app |

Both parts are installed, updated, approved and removed together, so their versions always match.

```toml
id = "acme.notes"
name = "Notes"
version = "1.2.0"
protocol = 1

[server]
command = ["./start"]

[permissions]
network = ["api.acme.dev"]
read = ["~/notes"]
secrets = ["ACME_API_KEY"]

[[tools]]
name = "notes_add"
description = "Save a note."
```

**Built so far:** the server part with tools, harnesses, ways to send notifications, and code hosts. The [guide for authors](../crates/plugins/GUIDE.md) has the whole manifest and every message. Everything that a plugin adds is in the manifest, so the user can read it before anything runs, and agents keep the same tools while a plugin restarts.

**Left for later,** each as a new section of the manifest and new methods: client parts, sandboxes, integrations, artifact kinds, hooks, version control, requests from a plugin to the hub, and a marketplace.

The server part will provide one or more of these:

| Type | What it does |
|---|---|
| **Sandbox** | Creates, connects to, stops and removes machines on a cloud provider |
| **Code host** | Connects GitHub, GitLab or another host for repositories and pull requests |
| **Integration** | Connects another service, such as Jira or Slack |
| **Artifact kind** | Adds a kind of artifact and how it is shown. See [005](./005-artifacts.md#custom-kinds). |
| **Hook** | Reacts to events, or approves or refuses an action before it happens |
| **Version control** | Adds a system other than Git. Runs next to the runner. |
| **Tools** | Adds tools for agents. The hub passes them on, so they work in every harness that supports MCP. |
| **Harness** | Adds a coding agent: a program that speaks ACP. Runs next to the runner. |

**Tools** go through the hub's own MCP server, so policy, questions to the user and the transcript work as for built-in ones. Names start with the plugin's, such as `jira_find_issue`. The user chooses who gets them: every worker, one project or only leaders. Without a choice, every agent gets them. Before that, the app shows about how many tokens they add. Any other MCP server can still be added to a project without a plugin.

- The user sees and approves a plugin's permissions when installing it, and again if they grow.
- **Operating system access is enforced** with the same restricted process as for agents. A plugin sees its own files, one folder to write in, and the folders and hosts it asked for. It can't reach the hub's address or other plugins. Where a computer can't limit a program, plugins with a server part don't start.
- **An update is used at once only if it comes from the same place and asks for no more.** Otherwise it waits for the user, and the old version goes on.
- **A harness is a program that is already installed on the machine,** and it runs with the limits of its agent, not those of the plugin.
- A plugin that crashes is restarted with increasing delays. One that keeps crashing is turned off, and the user is told.
- A hook that doesn't answer in time counts as a refusal if it guards an action. Otherwise it is skipped.
- GitHub support stays a crate of the hub for now. See [moving it](#moving-github-into-a-plugin).

### Client parts

- **The hub serves the files,** so every connected client gets the plugin without installing anything.
- **It runs in an isolated frame.** It can't read the app's page, storage or access token. This is enforced, unlike the server part's operating system access.
- **It talks to the app through MCP Apps messages,** the same as [artifacts](./005-artifacts.md#messages-between-a-page-and-the-app), using a small published package: call its own server part, read what the user is looking at, use the app's theme, and open or close itself.
- **It can only call its own server part.** The server part calls the hub with the permissions the user approved, so there is one set of permissions to understand.
- **It appears only in named places** that the app offers, such as a settings page or a panel beside an agent. A client ignores places it doesn't have, so custom clients can support some or none.
- **The plugin must work without it.** A command-line client has no interface to show.

The list of places depends on the web and desktop redesign and is agreed there. The manifest, isolation and messages are part of this specification.

### Code hosts

GitHub is one code host among several. Clients, agents and the rest of the hub see only our own model. A new host is a new plugin, with no change to the hub, the API or the apps.

```
clients, agents ──▶ /v1/pulls, MCP tools ──▶ pulls (rules, saved state) ──▶ code host plugin ──▶ GitHub, GitLab, …
```

**Version control is separate,** see [002](./002-server-architecture.md#version-control). Clone, fetch, push and branches don't go through a code host plugin, which only supplies short-lived access.

#### The model

| Ours | Values | GitHub | GitLab |
|---|---|---|---|
| **Pull request** | `draft`, `open`, `merged`, `closed` | Pull request | Merge request |
| **Mergeable** | `yes`, `no` with reasons, `unknown` | Mergeable state | Merge status |
| **Reasons** | `conflicts`, `checks_failing`, `checks_pending`, `review_needed`, `changes_requested`, `threads_open`, `behind`, `draft`, `merge_queue`, `not_allowed`, `other` | Several fields | Several fields |
| **Review** | `approved`, `changes_requested`, `commented`, `dismissed` | Review | Approval |
| **Thread** | Comments, `open` or `resolved`, and an optional file and line | Review thread | Discussion |
| **Check** | `pending`, `passed`, `failed`, `cancelled`, `skipped`, always for one commit | Check run, commit status | Pipeline job |

- Every item has our ID, the host's own ID as opaque text, and a link to open it there.
- An unknown value from a host becomes `other` or `unknown` with the host's text to show the user. It is never guessed.
- A plugin may add host-specific details for display. Hub rules and official apps never make decisions from them.

#### What a plugin implements

```
describe()                      → name, words to show, capabilities
match(remote_url)               → is this repository ours? Covers self-hosted addresses
access(repository)              → short-lived access for fetching and publishing
list_pulls(repository, filter)
get_pull(pull)                  → pull request, reviews, threads and checks, read together
open_pull / update_pull / merge_pull(pull, expected_commit, method)
add_comment / reply / resolve_thread / submit_review
changes(repository, cursor)     → what changed since, next cursor, when to ask again
webhook(headers, body)          → optional. Verifies the call and says what changed
```

- **Capabilities, not names.** Hosts differ, so a plugin declares what it supports: `request_changes`, `resolve_threads`, `draft`, `merge_methods`, `rerun_checks`, `webhooks`. Clients hide what is missing. No code outside a plugin asks "is this GitHub?".
- **The host's own words are shown.** `describe` supplies them, so a GitLab user reads "merge request". The API always says `pull`.
- **A change is only a hint.** The hub then calls `get_pull` and compares it with what it saved, so a missed or repeated webhook does no harm. Polling and webhooks behave the same.
- **`merge_pull` names the commit** that was reviewed. If the branch has moved, the merge is refused.
- **Errors are standard:** `not_found`, `not_signed_in`, `not_allowed`, `rate_limited` with a time to retry, `conflict`, `unsupported`, `unavailable`.
- **The host's own program does the asking, where there is one.** Requests to GitHub go through the user's `gh`, which adds the sign-in. Huxflux never reads, copies or stores it, as for agents.
- **A merge past the requirements is a request of its own,** with the capability `merge_past_requirements`. A host lists everything that stands in the way, also for someone who could go past it. The user's request names what is skipped, and is refused if something else came up. An ordinary merge says outright that nothing may be skipped, and a host that can't promise that refuses it.
- **So far, reading, opening and merging are built.** GitHub is a crate of the hub and GitLab is a [plugin](../crates/plugins/examples/gitlab/README.md): `recognise`, `recognise_pull`, `repository`, `changes`, `details` of several pull requests at once, and `open`, which returns the one that is there if it is repeated. Each answer says what it cost and what is left of the limit. To merge there are `merge_state`, `merge`, `merging` for one that takes longer, `set_draft`, `ask_reviewers` and `delete_line`. The capabilities are `open`, `draft`, `set_draft`, `ask_reviewers`, `merge`, `merge_past_requirements` and `delete_line`. A host without one of them keeps working as before. A host that needs several requests for each pull request says how many may be asked for at once. Reviewing, more capabilities and webhooks come with the features that use them.
- **The rules stay in the hub:** what counts as new, what the agent is told, retries, limits and permissions. A plugin only translates, so every host gets the same tested behaviour.

#### Client API

```
GET  /v1/pulls?agent=… or ?project=…    open ones first
GET  /v1/pulls/{id}
POST /v1/pulls                          open one
POST /v1/pulls/{id}/draft               draft, or ready for review
POST /v1/pulls/{id}/reviewers           ask again for a review
GET  /v1/pulls/{id}/merge               the ways, and what stands in the way
POST /v1/pulls/{id}/merge               for the user only, as all of these
POST /v1/pulls/{id}/reviews
POST /v1/pulls/{id}/comments
POST /v1/threads/{id}/reply
POST /v1/threads/{id}/resolve
GET  /v1/code-hosts                     names, words and capabilities
```

#### Proving it is neutral

**Built for reading, opening and merging:** [`hostkit`](../crates/hostkit/README.md) has the suite, and GitHub and GitLab both pass it. Webhooks come with that feature.

One implementation can't show that a standard is neutral. **GitHub and GitLab are built before the plugin protocol is declared stable.** Both pass the same published test suite, which covers renamed branches, forks, a new commit during a merge, rate limits, repeated webhooks and missing permissions.

Bitbucket, Azure DevOps and Forgejo are checked against the model on paper before then, so that gaps show up early.

#### Moving GitHub into a plugin

**Proposal, not decided.** A plugin can already be a code host, with the same rules and the same queue as GitHub. Moving GitHub would prove the protocol, and let others change it without building the hub. What stands against it now:

- **The sign-in.** GitHub goes through `gh`, which reads its login from the user's home and system keychain. A plugin can't reach those, and giving it the folder would give it the login. It would need its own sign-in, or a way to ask the hub to run `gh`.
- **Another program to keep running.** Every request passes through one more process, and if that fails, all pull requests wait.
- **Nothing to gain for the user** until someone wants to change it.

It moves when all of these are true:

1. The GitHub tests with injected faults, and the one that simulates a day with 100 workers, pass through the plugin with no more requests than today.
2. News isn't later than today, measured with the same tests, and a plugin that is killed during any request loses nothing.
3. The sign-in works without the plugin ever reading the login.
4. A second host, GitLab, has been built as a plugin and needed no change to the protocol.

**The last one isn't true yet.** GitLab is built, and what a code host answers didn't change. What surrounds it did, because it was made for one public host with one kind of limit:

- A code host has an address with a port and a path in place of a domain, and the user can give their own.
- The plugin gets that address when it starts, and may always reach it.
- A plugin explains how to get its keys, and a key is deleted when the address changes.
- A plugin says how many pull requests one question may be about. It was always 20.
- Limits can start again every minute. The hub used to take two that end less than a minute apart for the same one.

So the next host has to show whether it fits as it is.

Issue trackers have no model here. Agents use the trackers' own tools, see [tickets](./003-projects-and-terminology.md#tickets).

### Sandbox plugins

```
check()                 → or why it doesn't work, and what the user can do
start(everything)       → makes it run with these limits and this end, however far an earlier try came
stop(id)
remove(id)              → also its files. Succeeds if there is none
list()                  → every machine that this hub made
```

Docker on the user's computer follows the same standard ([sandboxes](../crates/sandboxes/README.md)). The [guide](../crates/plugins/GUIDE.md) has the exact messages for plugins, and [Vercel Sandbox](../crates/plugins/examples/vercel/README.md) is the first.

- **There is no separate create.** The hub chooses the ID and saves it first. It repeats `start` until it gets an answer, so a crash or a lost answer never makes a second machine.
- **The runner always calls the hub,** so nothing at the service has to be open. A hub at home is reached through its relay.
- The plugin only provides a machine and puts the hub's files on it. The runner connects with a code that works once, so a new provider is little work.
- **No forgotten machines on the user's bill.** The hub regularly compares `list` with its own records, and removes machines that the user deleted. One that it doesn't know stays until the user says so, because a hub from an old backup doesn't know its newer work. Every sandbox also has a maximum lifetime, which the service itself holds.
- **A plugin says what its service can't hold.** The hub shows that before a sandbox is made, and refuses a profile that asks for it.
- **Unfinished work is saved if a sandbox goes without the user asking for it,** always to the hub and never to a branch: before it ends at a service that keeps no files, and as a copy until a service has confirmed that it kept them. A file goes after 30 days. If saving fails, "Needs you" says ten minutes before the end what is at risk. A delete by the user saves nothing and waits for nothing. Both are settings, for all sandboxes and for one.
- **A worker outlives its sandbox.** Its conversation is on the hub. With the saved work, it goes on in a new sandbox or on another machine, under the same ID.
- **A sandbox pauses while nothing happens in it.** The hub stops one after ten quiet minutes and starts it again for the next message. If the service has no `kept_files`, the hub saves the work before and brings it back. A plugin does nothing for either. [How it works](../crates/sandboxes/README.md#paused-while-nothing-happens).
- The cloud account's key stays with the hub and the plugin. It never enters a sandbox.
- **Git access** is a credential of the profile, which the service adds outside of the sandbox. The hub can't make short-lived ones itself yet. Until then, use a token that ends soon and reaches only the needed repositories.

**[Modal](../crates/plugins/examples/modal/README.md) is built with its own package,** and never ran against the real service. The package belongs to the plugin and not to Huxflux. Its versions are locked, the user installs it with one command that runs nothing of it, and the hub copies it with the plugin.

- **The programs come with the image.** The package has functions for files and commands, but they go to hosts whose names come only with each sandbox, and the plugin would have to be allowed to reach them all.
- **So nothing can be run in a sandbox later.** The script and the code go in as variables when it is made. They leave the environment before anything else starts.

| Standard | There |
|---|---|
| `start` | `SandboxCreateV2` with the hub's ID as its name, `timeout_secs` for the end, and tags with the hub's mark. The code goes in as a variable that Modal promises not to store |
| `stop` | `SandboxTerminateV2`. Then Modal makes an image of the files, which gets a name and is what the next `start` uses |
| `remove` | The same, and deletes the images |
| `list` | `SandboxListPage` by tag |
| Limits | An outbound policy with names. It adds headers outside of the sandbox, like Vercel. It can change while the sandbox runs |
| Shared logins | A volume. That several sandboxes can write to it at once is from memory |

Modal's usual way to take such an image, while the sandbox still runs, goes to those same unknown hosts. So the plugin uses the experimental one that Modal takes at the end. Whether it worked is known only when the sandbox is gone.

**Kubernetes with Agent Sandbox fits on paper,** read from its `v1beta1` types:

| Standard | There |
|---|---|
| `start` | A `Sandbox` with the hub's ID in its name. `operatingMode: Running` |
| The end | `shutdownTime`, which the cluster holds |
| `stop`, `remove` | `operatingMode: Suspended`, and deleting it. Files stay in a volume from `volumeClaimTemplates` |
| `list` | A label with the hub's mark |
| Shared logins | A volume that several can use, if the cluster has one |
| Files and commands | Not part of the API. The hub's files come from an image, or through `exec` in the pod |
| Limits | A `NetworkPolicy`, which knows addresses and ports but no names |

The last row is open. Either the cluster has a network plugin that knows names, or a proxy of ours runs next to the sandbox and also adds credentials. Otherwise the plugin has to say that it can't choose hosts or hide credentials, and then only profiles that allow everything work.

## Notifications

The hub decides about notifications, so every app behaves the same.

- **What the hub does:** it knows the user's devices, what each wants to hear about, and what waits in "Needs you". It decides whether to notify, whom, and when to take a notification back.
- **When:** a question, an approval, a failed check, finished work, or a usage limit. The user chooses which, for everything or per worker and project, with quiet hours.
- **Not twice:** nothing is sent about what the user is looking at. Several things close together become one notification. Once answered on one device, or once the chat was read there, it disappears from the others. An iPhone can't guarantee that, so its app also cleans up when it starts.
- **Ways to send are replaceable:** Apple and Google for phones, Web Push for browsers, a plain webhook, and more through plugins. Open desktop apps use the event stream.
- **Phones need a push service.** Apple and Google accept messages only with a key that belongs to the app's publisher, and that key can't be in an open source hub. The hub sends to the publisher's push service, which passes it on. It is a [program of its own](../crates/phones/README.md), apart from the relay, so each can be hosted and restarted without the other.
- **Someone who publishes their own app** hosts the same push service with their own keys. The app tells the hub its address, so the hub needs no setting.
- **The push service can't read the text.** The hub encrypts it for the device, and the app decrypts it before showing it. If that fails, it shows only "Something needs you".
- **Taking back isn't reliable on an iPhone,** because Apple delivers silent messages only when it suits. So an app also cleans up whenever it runs.
- **Answering from the notification** goes to the hub with the device's own access, and counts as the user.
- A device that is removed, or that Apple or Google reports as gone, gets nothing more.

## Decided against, for now

- **gRPC:** harder to use from a browser or a script, and JSON is fast enough at our scale.
- **A2A between a leader and its workers:** they share one hub, which already tracks their tasks, permissions and budgets. A2A is for agents outside it.
- **WebAssembly plugins:** sandboxed, but plugin authors get fewer languages and libraries. Worth revisiting for computers that can't limit a program.
- **Client-only plugins:** every plugin has a server part. That can be added later without changing the manifest.
- **Client plugins that load code directly into the app:** more flexible, but a plugin could then read everything, and each app redesign would break it.
