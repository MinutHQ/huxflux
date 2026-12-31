# connections

Work that agent systems outside Huxflux ask for, over standard protocols. Such a system can be a server with agents for many people. The plan is in [004](../../plans/004-protocols.md), and the [guide](./GUIDE.md) is for whoever connects one. Who may do what is in [access](../access).

**Owns:** requests, the keys that make repeating one safe, what outside agents were told about them, and the addresses to call back. Tables start with `connections`.

**Public surface**

| Item | What it does |
|---|---|
| `routes` | `/mcp` and `/a2a`, which accept only keys of connections, and the public agent card |
| `ask`, `add_words`, `answer`, `reply`, `stop_request` | What an outside agent can do. `reply` answers or adds, whichever fits. |
| `add_callback`, `remove_callback`, `CallbacksService` | Calls an address when a request changes |
| `progress` | How a request stands |
| `refresh`, `ConnectionsService` | Notices what changed, tells who asked, and stops the work of removed connections |

**Events,** all about `connection:<id>`: `request.changed`, `request.needs_input`, `request.finished`, `project.completed`, `project.blocked` and `pull_request.opened`.

## Requests

A request is one thing that an outside agent asked for. Each protocol shows the same request in its own form.

| Kind | What happens |
|---|---|
| `worker` | A new worker does it. Its last words are the result. |
| `message` | More for an agent that worked on an earlier request |
| `task` | A new worker does it. It is done once the user or their checks accept the work. |
| `project` | A leader splits a larger goal among workers. Needs a right of its own. |

## Rules

- **No second way in.** Everything goes through the commands that apps use, as `Caller::Outside`. They check the rights each time.
- **How a request stands is worked out from the work,** not kept beside it. So it can't differ from what the user sees. Only its end is saved, and it is final.
- **Requests of others don't exist.** The answer is the same as for an ID that was never given.
- **Taking back a key counts at once,** also in the middle of a long answer. What it started is stopped.
- **What the user is asked stays with the user.** The outside agent is told only that the work waits for the user. If the user allowed it, it can answer for one time, never for always.
- **An unclear choice is refused.** If it may use several repositories, machines or harnesses, it has to name one.
- **Repeating is safe with a key.** The same key with other content is refused.
- **What an outside agent writes is never the user's word.** Agents are told so, and it can't be the reason for a permission.
- **Limits:** 100,000 letters in a text, 1 MB in a message, 50 open requests, 16 answers at once that wait or stream, 50 streams of events, and five agents that pass something on.

## MCP

Version 2026-07-28, and 2025-11-25, 2025-06-18 and 2025-03-26 for older clients. Seven tools that cost less than 800 tokens together: `start_work`, `get_request`, `send_message`, `answer`, `stop_request`, `read_artifact` and `get_options`. Files of artifacts are resources too.

- **Tasks,** the [extension](https://github.com/modelcontextprotocol/ext-tasks) for 2026-07-28: `start_work` and `send_message` give a task to clients that know it. Others get the request and ask with `get_request`, which can wait.
- **Failed work is a completed task with an error in its result.** `failed` is only for errors of the protocol.
- **Events,** an [extension in beta](https://github.com/modelcontextprotocol/ext-events): polling and streams. We follow [this text](https://github.com/modelcontextprotocol/ext-events/blob/537c03d0815f422ce2b347651185164d53abbd32/specification/beta/events/events.mdx), and the tests check each message against its schema. The next version can change it.
- **An event says only what happened and to which request.** Texts are read with the usual access. A new field has to be listed in `connections_events.rs`.

## A2A

Version 1.0 in its HTTP and JSON form, with streams and push notifications. An A2A task is a request, and its context is the agent that works on it.

| State | Request |
|---|---|
| `WORKING`, `INPUT_REQUIRED`, `COMPLETED`, `FAILED`, `CANCELED` | The same |
| `AUTH_REQUIRED` | Works, but only the user can let it go on |

- **The public card says nothing about the user.** What a key can use is in the extended card.
- **Artifacts:** the last words, then pull requests, then files. A file over 512 KB, or beyond 2 MB in one task, is only named.
- **Only approved addresses are called,** checked when they are added and again before each call. No redirect is followed. Addresses and their secrets are deleted with the end of the task or the connection.
- **A call tells the newest state,** not each one in between. After a failure, the hub tries five more times within three hours.

## Not here yet

- Files in messages of A2A, its JSON-RPC and gRPC forms, signed cards, and the history of a task.
- Work that our agents hand to others over A2A.
- Webhooks for events of MCP, and `subscriptions/listen` for tasks.
- Signing in with OAuth. The user makes a key and gives it to the other system.
- Outside events that start work here.
