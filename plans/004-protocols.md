# 004 — Protocols

Status: draft for review. Part of the server rewrite, see [002 — Architecture](./002-server-architecture.md). Terms are defined in [003](./003-projects-and-terminology.md).

We reuse a standard where one fits, and publish a small specification where none does.

| Connection | Protocol | Ours? |
|---|---|---|
| Client → hub | HTTP and JSON, described by OpenAPI | Standard format, our API |
| Hub → client | Server-Sent Events | Standard format, our events |
| Terminal ⇄ client | WebSocket | Standard format |
| Agent → hub | MCP | Standard |
| Runner ⇄ harness | ACP, or a native adapter | Standard where it fits |
| Hub ⇄ runner | Runner protocol | Ours |
| Hub ⇄ plugin server part | Plugin protocol, JSON-RPC 2.0 over stdio | Ours, on a standard base |
| App ⇄ plugin client part | Messages to an isolated frame, JSON-RPC 2.0 | Ours, on a standard base |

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
GET    /v1/agents/{id}/messages?before={cursor}&limit=50
POST   /v1/approvals/{id}/decide
GET    /v1/machines
```

- Actions that aren't simple edits are named (`/start`, `/stop`), instead of changing a status field.
- Every `POST` accepts an `Idempotency-Key`. A client that lost the reply can safely repeat the request.
- Lists use cursors.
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
GET /v1/events?after=184220&topics=projects,agent:agt_7f3
```

```
id: 184221
event: task.completed
data: {"at":"2026-12-28T20:14:03Z","actor":"agt_9c1","task":{"id":"tsk_41","status":"done"}}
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
| Everyone | `ask_user`, `share_file` |
| Worker on its own | `merge`, `open_pull_request`, `record_grant` |
| Anyone with a task | `get_my_task`, `report_progress`, `report_blocked`, `submit_task` |
| Leader | `get_project`, `create_task`, `update_task`, `assign_task`, `start_worker`, `message_worker`, `stop_worker`, `merge`, `open_pull_request`, `record_grant` |

This replaces today's `<huxflux:…>` tags in the agent's text, where a failed request disappears silently. A tool call always returns a result or an error the agent can act on.

## Runner protocol

JSON messages over one WebSocket. **Either side may open it:** a runner on a VM calls the hub, while a hub on a laptop calls a runner inside a sandbox. After the first exchange both cases are identical.

```
runner → hub   hello       runner ID, version, capabilities, running agents, last command seen
hub → runner   welcome     last event received
hub → runner   command     id, lease, action
runner → hub   event       sequence number, lease, content
hub → runner   ack         events saved up to this number
both           ping / pong
```

Commands: `prepare_workspace`, `start_turn`, `send_input`, `answer`, `stop_turn`, `run_gate`, `merge`, `open_terminal`, `read_file`, `diff`, `remove_workspace`.

- **Nothing is lost.** The runner writes events to disk and keeps them until the hub confirms they are saved.
- **Nothing is done twice.** Commands have IDs, and a runner that has already carried one out replies with the same result.
- **Only one machine runs an agent.** Each placement has a lease number. If an agent moves and its old machine returns, messages with the old lease are refused and that copy is stopped.
- **Reconnecting is a comparison.** The runner reports what is really running, and the hub corrects its records.
- **Disk is limited.** If a long disconnection fills the buffer, streamed text is dropped first. After that the runner pauses its agents.

## Harnesses

Each harness has an adapter in the runner that turns its output into our events: text, thinking, tool call, tool result, question, usage and end of turn. The adapter also declares what the harness supports. No other code checks which harness is in use.

- **Claude Code:** a native adapter over its JSON streaming mode, because questions, messages sent mid-turn and background work depend on it.
- **ACP agents:** one adapter covers any agent that speaks ACP v1. ACP v2 is in [preview](https://agentclientprotocol.com/announcements/acp-v2-preview) and is adopted once stable.
- **ACP is not used between hub and runner:** its [only defined transport is stdio](https://agentclientprotocol.com/protocol/v2/transports), and it has no concept of machines, leases or replay.

## Plugins

A plugin is one package with one manifest. It has a **server part**, and may also have a **client part**:

| Part | What it is | Where it runs |
|---|---|---|
| **Server** | A program in any language | Next to the hub, or next to the runner for a harness |
| **Client** (optional) | A small web interface | Inside the web, desktop or mobile app |

Both parts are installed, updated, approved and removed together, so their versions always match.

```toml
id = "acme.sandbox"
version = "1.2.0"
protocol = 1

[server]
command = ["./acme-sandbox"]
provides = ["sandbox"]

[client]                          # leave out for a server-only plugin
entry = "client/index.html"
places = ["settings", "machine.panel"]

[permissions]
network = ["api.acme.dev"]
secrets = ["ACME_API_KEY"]
events = ["machine.*"]
```

The server part provides one or more of these:

| Type | What it does |
|---|---|
| **Sandbox** | Creates, connects to, stops and removes machines on a cloud provider |
| **Integration** | Connects a service such as GitHub, Jira or Slack |
| **Hook** | Reacts to events, or approves or refuses an action before it happens |
| **Harness** | Adds a coding agent that doesn't speak ACP. Runs next to the runner. |

Agent tools need no plugin type, because any MCP server can be added to a project.

- The user sees and approves a plugin's permissions when installing it, and again if they grow.
- **Hub permissions are enforced. Operating system access is not, in the first version:** a plugin runs as the user and could ignore its declared network list. The install screen must say this clearly.
- A plugin that crashes is restarted with increasing delays. One that keeps crashing is turned off, and the user is told.
- A hook that doesn't answer in time counts as a refusal if it guards an action. Otherwise it is skipped.
- GitHub support is built as a plugin, to prove the protocol is good enough for real use.

### Client parts

- **The hub serves the files,** so every connected client gets the plugin without installing anything.
- **It runs in an isolated frame.** It can't read the app's page, storage or access token. This is enforced, unlike the server part's operating system access.
- **It talks to the app through messages,** using a small published package: call its own server part, read what the user is looking at, use the app's theme, and open or close itself.
- **It can only call its own server part.** The server part calls the hub with the permissions the user approved, so there is one set of permissions to understand.
- **It appears only in named places** that the app offers, such as a settings page or a panel beside an agent. A client ignores places it doesn't have, so custom clients can support some or none.
- **The plugin must work without it.** A command-line client has no interface to show.

The list of places depends on the web and desktop redesign and is agreed there. The manifest, isolation and messages are part of this specification.

### Sandbox plugins

```
create(spec, tag)  → machine
connect(machine)   → an address the hub can reach, or "runner calls hub"
stop(machine) / resume(machine)
destroy(machine)
list(tag)          → every machine we created
```

- The plugin only provides a machine. The hub installs the runner with a single-use code, so a new provider is little work.
- **No forgotten machines on the user's bill.** The hub regularly compares `list` with its own records, and removes machines nothing uses. Every sandbox also has a maximum lifetime.
- The cloud account's key stays with the hub and the plugin. It never enters a sandbox.
- A sandbox gets short-lived Git access, limited to the project's repositories where the Git host supports that.

## Decided against, for now

- **gRPC:** harder to use from a browser or a script, and JSON is fast enough at our scale.
- **A2A:** useful for agents from different organisations. It can be added as a plugin.
- **WebAssembly plugins:** sandboxed, but plugin authors get fewer languages and libraries. Worth revisiting to solve the operating system access problem above.
- **Client-only plugins:** every plugin has a server part. That can be added later without changing the manifest.
- **Client plugins that load code directly into the app:** more flexible, but a plugin could then read everything, and each app redesign would break it.
