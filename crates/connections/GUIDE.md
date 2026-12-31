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

## Get a key

The user of the hub makes one for each system, with exactly what it may use. The answer shows the key once.

```
POST /v1/connections
{
  "name": "Support agents",
  "rights": {
    "repositories": ["<id>"], "machines": ["<id>"], "harnesses": ["claude"],
    "access": { "isolation": "restricted" },
    "workers": 3, "tokens": 2000000,
    "projects": false, "answers_permissions": false,
    "callbacks": ["https://agents.example.com/huxflux"]
  }
}
```

- `PUT /v1/connections/{id}` changes the rights, and `DELETE` takes the key back. Both count at once. A removed key also stops the work.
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

Send the same `key` again after a lost answer, and nothing starts twice. Clients that know the Tasks extension get a task. The events are in beta.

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

## If your agents pass work on

Send how many agents have passed it on, as `huxflux/hops`: in `_meta` for MCP, in `metadata` for A2A. The hub refuses more than five, so that two systems can't keep each other busy for ever.

## Reach a hub at home

**With a relay that gives web addresses:** the user runs `huxflux remote --outside on` on the hub's computer. It shows an address such as `https://4f0c….hubs.example.com`. Use it in place of `http://127.0.0.1:4380`, with your key as before. Ordinary clients work, and nothing has to be installed. The encryption ends at the hub, so [the relay can't read your work](../remote/README.md#a-web-address-for-outside-agents). It needs TLS 1.3. While the hub is away, connections fail with a TLS alert, so try again later.

**With an HTTPS address of your own,** such as a reverse proxy or a tunnel, let through only these paths:

```
/mcp
/a2a/*
/.well-known/agent-card.json
```

Pass on the `Host` header and set `X-Forwarded-Proto: https`, because the card names the address where it was read. Turn off buffering, or streams arrive late. Everything else on the hub, `/v1` above all, stays closed.
