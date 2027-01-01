# Give work to Huxflux from another agent system

Your agents can start work on a hub, follow it, answer questions and read the results. Use **MCP** if your agents call tools. Use **A2A** if your server hands over work itself. Both show the same work, so you can mix them.

Try it with the examples, which use the official TypeScript packages and need Node 22.18 or newer:

```
cd crates/connections/examples
npm ci --ignore-scripts
HUXFLUX_URL=http://127.0.0.1:4380 HUXFLUX_KEY=… node mcp.ts "Fix the failing test in the billing code"
HUXFLUX_URL=http://127.0.0.1:4380 HUXFLUX_KEY=… node a2a.ts "Fix the failing test in the billing code"
```

- [`examples/mcp.ts`](./examples/mcp.ts): starts work as an MCP task, answers a question and prints the result.
- [`examples/a2a.ts`](./examples/a2a.ts): the same over A2A.
- [`examples/events.ts`](./examples/events.ts): lets the hub call it when an agent asks or is done, and checks the signature. It needs `HUXFLUX_WEBHOOK` too.

## Connect

The user presses "Connect Huxflux" in your system and allows it in their own Huxflux app. Nothing is copied. This is the sign-in of the MCP specification (OAuth 2.1), and it is the same for A2A, so use an ordinary library.

**What you need from the user is one thing:** the address of their hub, which your system and their browser can reach. That is the address of the [relay](#reach-a-hub-at-home) or their own with HTTPS. `http://127.0.0.1:4380` works only for a program on the hub's computer.

- **MCP:** give the official client an `authProvider`, and it does the rest at `https://<hub>/mcp`.
- **A2A:** the card has the addresses, in `securitySchemes.connect`. Ask for the scope `work` with PKCE, and for the `resource` `https://<hub>` if you also use MCP.

What happens:

1. Your system sends the user's browser to the hub. The page shows a code, and waits.
2. "Needs you" in the user's app shows who asks. They type the code, choose the rights, and can change the name and picture.
3. The browser goes back to your system, which trades the grant for tokens within a minute. After five minutes without an answer, start again.

The result is an ordinary connection, as if the user had made a key.

- **Publish a [client ID metadata document](https://datatracker.ietf.org/doc/draft-ietf-oauth-client-id-metadata-document/)** at an HTTPS address, with `client_id` (that address), `client_name`, `redirect_uris` and `logo_uri`. The user then sees your host as checked. Without one, libraries register by themselves, and the user reads that nobody has checked you.
- Use `token_endpoint_auth_method` `none`. Redirects go to HTTPS or to a program on the user's computer.
- **Save the newest refresh token before you use the new access,** and never renew twice at the same time. Each works once, and an old one signs you out. Then the user connects again, which makes a new connection.
- An access token lasts an hour, and a refresh token 90 days after its last use.
- **Serve many people?** Each of them connects on their own, and you keep the tokens of each apart.

## Get a key

For scripts, and for systems without a sign-in. The user of the hub makes one for each bot or system, with exactly what it may use. The answer shows the key once.

```
POST /v1/connections
{
  "name": "Helper", "picture": null,
  "rights": {
    "repositories": ["<id>"], "machines": ["<id>"], "harnesses": ["claude"],
    "access": { "runs_in": "machine", "level": "limited" },
    "workers": 3, "tokens": 2000000,
    "projects": false, "answers_permissions": false,
    "callbacks": ["https://agents.example.com/huxflux"]
  }
}
```

- **Whoever can use your bot can do here what these rights allow.** The hub sees only the key, and can't tell people apart. Who may use the bot is decided in your system.
- Everything that comes with the key is shown under this `name` and `picture`, marked as a bot. The picture is the hash of a PNG, JPEG, GIF or WebP of at most 1 MB that the user has uploaded with `/v1/uploads`.
- `runs_in` is `machine`, `local_sandbox` or `cloud_sandbox`. `level` is `limited`, or `full` for everything in that place.
- `PUT /v1/connections/{id}` changes the name, picture and rights, and `DELETE` takes the key back. Both count at once. A removed key also stops the work.
- **Serve many customers?** Make one connection for each. A connection sees all of its own work, so a shared key lets your customers' agents see each other's.
- Keep the key on your server. Never put it into a prompt.

## MCP

Connect to `/mcp` with the key as a bearer token. `get_options` says which repositories, machines and harnesses the key can use. If there is only one of each, leave them out.

| Tool | What it does |
|---|---|
| `start_work` | A worker, a task or a project |
| `get_request` | How it stands. It can wait for the next news. |
| `send_message` | More for the same agent |
| `answer`, `stop_request` | Answer a question, or stop |
| `read_artifact`, `get_options` | Read a result, or see what you can choose |

Send the same `key` again after a lost answer, and nothing starts twice. Clients that know the Tasks extension get a task.

## A2A

The card is at `/.well-known/agent-card.json`. After signing in, the extended card names what the key can use.

| You send | What happens |
|---|---|
| A message | A new task, done by a new worker |
| A message with a `contextId` | A new task for the same worker, which remembers the earlier ones |
| A message with a `taskId` | An answer, if the task asks something. Otherwise more for its worker. |

Choose with `metadata`: `huxflux/kind` (`worker`, `task` or `project`), `huxflux/title`, `huxflux/repository`, `huxflux/machine`, `huxflux/harness`, and for a project `huxflux/workers` and `huxflux/tokens`. If a task asks several things, `huxflux/question` names the one that you answer.

- `TASK_STATE_INPUT_REQUIRED`: your agent can answer. The message has the question and the schema of the answer. Text is enough for a question with one text field.
- `TASK_STATE_AUTH_REQUIRED`: only the user of the hub can go on. Tell your user, and wait.
- The first artifact is the answer in plain words. Pull requests and files follow.

**To be called back,** add a `taskPushNotificationConfig`. Its address has to be below one of the connection's `callbacks`. You get the newest state of the task, sometimes twice. Check the `Authorization` header that you asked for.

## How you hear that something happened

| | MCP | A2A | Choose it if |
|---|---|---|---|
| **Webhook:** the hub calls you | `events/subscribe` | `taskPushNotificationConfig` | you have a server with an HTTPS address. Nothing has to stay open. |
| **Open connection** | `subscriptions/listen` for tasks, `events/stream` for events | `SubscribeToTask` | your program runs all the time, but nobody can call it |
| **Asking** | `tasks/get`, `events/poll`, or `get_request` with `wait_seconds` | `GetTask` | your client knows nothing else |

**How a question gets answered:**

1. An agent asks something. Your system gets `request.needs_input` over MCP, or the task with `TASK_STATE_INPUT_REQUIRED` over A2A.
2. An MCP event has only the ID of the request. Read the question with `tasks/get` or `get_request`. With A2A, the task has it already.
3. Your agent or your user decides. Send the answer with `tasks/update` or the tool `answer`, or as an A2A message with the `taskId`.
4. The agent goes on. You hear `request.finished`, or the next question.

If a question is only for the user of the hub, you hear nothing to answer. The request then says what it waits for.

**Events of MCP,** which are in beta. All have `request`, and never the text of a chat:

| Event | Also has |
|---|---|
| `request.needs_input`, `request.finished`, `project.completed`, `project.blocked` | `state` |
| `message.sent`: an agent has finished saying something. Read it as `last_message` or `result` of the request. | |
| `pull_request.opened`, `.merged`, `.closed`, `.checks_passed`, `.checks_failed` | `url` |
| `artifact.published`: a new artifact or version | `artifact`, `version` |
| `artifact.commented` | `artifact`, `comment` |

**For a webhook over MCP:**

- The address has to be below one of the connection's `callbacks`, with HTTPS and a public address.
- Check `webhook-signature` with the secret that you sent, as [Standard Webhooks](https://www.standardwebhooks.com) describes it. The official client does it for you. To change the secret, subscribe again with the new one: for an hour, calls are signed with both.
- Save the news, then answer with `2xx` within 10 seconds. The same news can come twice, so skip a `webhook-id` that you know.
- A subscription ends after an hour unless you choose up to 24 hours with `ttlMs`. Subscribe again before `refreshBefore`.
- If you can't be reached, the hub tries five more times within three hours, then pauses. Subscribing again goes on where it stopped, and `deliveryStatus` says what was wrong.
- `{"type": "gap"}` means that you missed some: read how your requests stand. `{"type": "terminated"}` means that the user has taken back the access.

## In the chat

Your bot and the user share the chat of each piece of work. Its ID is the `contextId` in A2A.

- **The user or the worker can write to your bot there.** This arrives like a question: "The user writes to you: …". Answer it the same way, with text. The task ends once it is answered.
- **After your work there has ended,** it is a new task in the same context. MCP tells it with `request.needs_input`. A2A has no message for a new task, so look for it from time to time with `ListTasks`, the `contextId` and `TASK_STATE_INPUT_REQUIRED`.
- **Write `@user`** in a message to show it to the user as well, who gets a notification. It still goes to the worker.
- **After ten messages** between your bot and a worker, the next one waits for the user. The user can also mute your bot.

## If your agents pass work on

Send how many agents have passed it on, as `huxflux/hops`: in `_meta` for MCP, in `metadata` for A2A. The hub refuses more than five, so that two systems can't keep each other busy for ever.

## Reach a hub at home

**With a relay that gives web addresses:** the user runs `huxflux remote --outside on` on the hub's computer. It shows an address such as `https://4f0c….hubs.example.com`. Use it in place of `http://127.0.0.1:4380`, with your key, or to [connect](#connect). Ordinary clients work, and nothing has to be installed. The encryption ends at the hub, so [the relay can't read your work](../remote/README.md#a-web-address-for-outside-agents). It needs TLS 1.3. While the hub is away, connections fail with a TLS alert, so try again later.

**With an HTTPS address of your own,** such as a reverse proxy or a tunnel, let through only these paths:

```
/mcp
/a2a/*
/.well-known/agent-card.json
/.well-known/oauth-protected-resource*
/.well-known/oauth-authorization-server
/oauth/*
```

Pass on the `Host` header and set `X-Forwarded-Proto: https`, because the card and the sign-in name the address where they were read. Turn off buffering, or streams arrive late. Everything else on the hub, `/v1` above all, stays closed.
