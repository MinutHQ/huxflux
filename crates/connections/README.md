# connections

Work that agent systems outside Huxflux ask for, over standard protocols. Such a system can be a server with agents for many people. The plan is in [004](../../plans/004-protocols.md), and the [guide](./GUIDE.md) is for whoever connects one. Who may do what is in [access](../access).

**Owns:** requests, the keys that make repeating one safe, what outside agents were told about them, and the addresses to call: callbacks for A2A, webhooks for MCP. Tables start with `connections`.

**Public surface**

| Item | What it does |
|---|---|
| `routes` | `/mcp` and `/a2a`, which accept only keys and tokens of connections, the public agent card, and signing in |
| `ConnectService` | Ends requests to connect that the user didn't answer in time |
| `ask`, `add_words`, `answer`, `reply`, `stop_request` | What an outside agent can do. `reply` answers or adds, whichever fits. |
| `add_callback`, `remove_callback` | An address that hears when a request changes, for A2A |
| `subscribe`, `unsubscribe` | An address that gets events, for MCP |
| `CallbacksService`, `Outbound`, `Names` | Makes these calls, and the only way from the hub to such an address |
| `progress` | How a request stands |
| `refresh`, `ConnectionsService` | Notices what changed, tells who asked, and stops the work of removed connections |

**Events,** all about `connection:<id>`: `request.changed`, `request.needs_input`, `request.finished`, `project.completed`, `project.blocked`, `message.sent`, five about pull requests (`pull_request.opened`, `.merged`, `.closed`, `.checks_passed`, `.checks_failed`), `artifact.published` and `artifact.commented`. The last eight come from what happens to agents, pull requests and artifacts, in `connections_happenings.rs`.

## Requests

A request is one thing that an outside agent asked for. Each protocol shows the same request in its own form.

| Kind | What happens |
|---|---|
| `worker` | A new worker does it. Its last words are the result. |
| `message` | More for an agent that worked on an earlier request, or something that was written to the outside agent in that chat |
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
- **What an outside agent writes is never the user's word.** It is shown under the name and picture of its connection, as a bot. Agents are told so, and it can't be the reason for a permission.
- **What is written to the outside agent in a chat is a question** of its newest open request there, which then ends only after the answer. Without an open one, there is a new request in the same chat. So it is heard like any other question, and nothing in the protocols is our own.
- **Limits:** 100,000 letters in a text, 1 MB in a message, 50 open requests, 16 answers at once that wait or stream, 50 streams of events or tasks with 100 tasks in each, 50 webhooks, and five agents that pass something on.

## MCP

Version 2026-07-28, and 2025-11-25, 2025-06-18 and 2025-03-26 for older clients. Seven tools that cost less than 800 tokens together: `start_work`, `get_request`, `send_message`, `answer`, `stop_request`, `read_artifact` and `get_options`. Files of artifacts are resources too.

- **Tasks,** the [extension](https://github.com/modelcontextprotocol/ext-tasks) for 2026-07-28: `start_work` and `send_message` give a task to clients that know it. Others get the request and ask with `get_request`, which can wait.
- **`subscriptions/listen` tells how tasks stand** at once and after each change, so nobody has to keep asking. It ends when all of them have ended. Tasks of others are left out of its first message, like all else that this server doesn't announce.
- **Failed work is a completed task with an error in its result.** `failed` is only for errors of the protocol.
- **Events,** an [extension in beta](https://github.com/modelcontextprotocol/ext-events): polling, streams and webhooks. We follow [this text](https://github.com/modelcontextprotocol/ext-events/blob/537c03d0815f422ce2b347651185164d53abbd32/specification/beta/events/events.mdx), and the tests check each message against its schema. The next version can change it.
- **An event says only what happened and to which request.** Texts are read with the usual access. A new field has to be listed in `connections_events.rs`.

- **Webhooks** are signed and use HTTPS. They last an hour unless the client chooses 5 minutes to 24 hours, and renews them. The user's approval of an address replaces the challenge of the extension, as the text allows.

- **What the user and an agent say to each other directly isn't told,** not even that it happened.
- **Each change of a pull request is told once,** and the result of its checks once for each commit. Running checks again is only news if they end differently.

## Signing in

OAuth 2.1 as [MCP asks for it](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization), for MCP and A2A alike. The state is in [access](../access), and here are the addresses and the page.

| Address | What |
|---|---|
| `/.well-known/oauth-protected-resource`, `…/mcp`, `…/a2a` | RFC 9728. Every 401 names it. |
| `/.well-known/oauth-authorization-server` | RFC 8414 |
| `/oauth/authorize`, `/oauth/wait/{page}` | Start, and the page that waits for the user |
| `/oauth/token`, `/oauth/revoke` | Tokens |
| `/oauth/register` | RFC 7591, for clients without a document of their own. MCP is giving it up, but common clients still use it. |

- **Only where nobody can read along:** with HTTPS, or on this computer.
- **The page can't allow anything.** It doesn't know who looks at it. It shows a code, which the user types into an app.
- **A client is the address of its document,** whose host is shown to the user as checked. Name and logo are suggestions. One that registered instead has proved nothing, and the user is told so. Nothing is saved for it: its ID contains what it said.
- **Documents and logos are loaded like callbacks:** never from a private network, without redirects, and two at once.
- **Wrong requests are answered on the page,** never with a redirect, so the hub can't be used to send people elsewhere. After declining there is only a link.
- **The whole hub is one resource too.** A token for `https://hub` opens MCP and A2A, one for `https://hub/mcp` only that.

## Calling an address

A2A and MCP share this.

- **Only approved addresses are called,** checked when they are added and again before each call. No redirect and no proxy is followed.
- **Never into a private network.** The hub checks each address that a name leads to, for each connection. Only a program on the hub's own computer can be called, if the user approved exactly that.
- **Saved with what happened,** so a restart loses nothing. The same news can come twice.
- **After a failure,** the hub tries five more times within three hours. A webhook then pauses until its client subscribes again. Beyond 1000 waiting events, it gets one message that some are missing.
- **One receiver that hangs holds up nobody.** A call takes at most 10 seconds, and there are 2 at once for a webhook, 8 for a connection and 64 in all.
- **Taking back the key ends webhooks at once.** Each gets a last signed message that says so. If only the address was withdrawn, it hears nothing more.
- Addresses and secrets are encrypted in the database.

## A2A

Version 1.0 in its HTTP and JSON form, with streams and push notifications. An A2A task is a request, and its context is the agent that works on it.

| State | Request |
|---|---|
| `WORKING`, `INPUT_REQUIRED`, `COMPLETED`, `FAILED`, `CANCELED` | The same |
| `AUTH_REQUIRED` | Works, but only the user can let it go on |

- **The public card says nothing about the user.** What a key can use is in the extended card.
- **Artifacts:** the last words, then pull requests, then files. A file over 512 KB, or beyond 2 MB in one task, is only named.
- **A call tells the newest state,** not each one in between. Addresses and their secrets are deleted with the end of the task or the connection.

## Not here yet

- Files in messages of A2A, its JSON-RPC and gRPC forms, signed cards, and the history of a task.
- Work that our agents hand to others over A2A.
- For signing in: clients with a secret or a key of their own (`private_key_jwt`), tokens bound to a client (DPoP), and more than one scope. The user chooses the rights instead.
- Outside events that start work here.
