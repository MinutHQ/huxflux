# Write a plugin

A plugin is a folder with a `plugin.toml` and a program in any language. The hub starts the program and talks to it over its input and output. Copy one of the examples to begin:

- [`examples/notes`](./examples/notes): two tools for agents, in TypeScript without a build step.
- [`examples/ntfy`](./examples/ntfy): a way to send notifications, in Python.

Check it as often as you like. Your plugin runs with the same limits as later, and gets test values for its secrets:

```
huxflux plugin check ./my-plugin
```

Then add the folder, or a `.tar.gz` of it, with `POST /v1/plugins {"from": "/full/path"}`. The user approves it with `POST /v1/plugins/{id}/approve {"copy": "…"}`, where `copy` is what `GET /v1/plugins` shows as waiting.

## plugin.toml

```toml
id = "acme.notes"            # yours, then the plugin's
name = "Notes"
description = "Lets agents keep notes."
version = "1.0.0"
protocol = 1

[server]
command = ["./start"]        # a file of the plugin starts with ./, anything else is looked up in PATH

[permissions]                # leave out what you don't need
network = ["api.acme.dev"]   # or "*.acme.dev"
read = ["~/notes"]
change = []
secrets = ["ACME_KEY"]       # the user gives the value

[[tools]]
name = "notes_add"           # starts with the plugin's name
description = "Save a note."
input = { type = "object", properties = { text = { type = "string" } }, required = ["text"] }

[notifications]
fields = ["topic"]           # what the user has to say to be reached

[[harnesses]]                # a coding agent that speaks ACP
name = "acme-notes"          # the id with - instead of .
title = "Acme"
program = "acme"             # must be installed on the machine
arguments = ["--acp"]

[code_host]
domain = "code.acme.dev"
name = "Acme Code"
pull = "merge request"
pull_path = "/{repository}/-/merge_requests/{number}"
can_open = true
```

A plugin that only adds coding agents needs no `[server]`.

## What it can reach

Only this. On Linux the operating system holds it to that. On macOS it should too, but nobody has tried yet. Where it isn't possible, the plugin doesn't start.

- **Its own files,** which it can't change. It runs in that folder.
- **One folder to write in,** given as `data` when it starts. It stays when the plugin is updated.
- **The folders and hosts in its permissions.** The network goes through a proxy, which `HTTPS_PROXY` names. Most HTTP libraries use it by themselves. Node does with `NODE_USE_ENV_PROXY=1`, which is set.
- **Its secrets,** as environment variables.

It can't reach the hub's address, other plugins or anything else of the user. An update that asks for more waits until the user approves it.

## Messages

[JSON-RPC 2.0](https://www.jsonrpc.org/specification), one message on each line, at most 8 MB. Only answers belong in the output. What you write to the error output is shown to the user if the plugin fails.

Several requests can arrive before you have answered the first. Answer in any order. Refuse a method that you don't know with code `-32601`. End when your input ends. A message without an `id` needs no answer: `cancel` has the `id` of a request that nobody waits for any more.

| Method | You get | You answer |
|---|---|---|
| `initialize` | `protocol`, `id`, `data` | `{"protocol": 1, "id": "acme.notes"}` within 20 seconds |
| `tools/call` | `name`, `arguments`, `agent`, `project` | `{"text": "…"}` within 80 seconds |
| `notifications/send` | `id`, `address`, `content` | `{}` within 7 seconds |
| `code_host/repository` | `repository` | `name`, `parent`, `main_line` |
| `code_host/changes` | `repository`, `cursor` | `pulls`, `cursor`, `is_complete` |
| `code_host/details` | `repository`, `numbers` | a list, without those that don't exist |
| `code_host/open` | `repository`, `pull` | the pull request, also if there was one already |

**Tools.** Check the arguments yourself, because an agent wrote them. An error's message goes to the agent, so say what to do instead. The user's rules decide before you are called.

**Notifications.** `content.action` is `show`, with a `title` and `text`, or `take_back`. The same `id` can arrive twice. In an error, `data.kind` says what to do next: `later` to try again, with `after_ms` if you know when, `gone` if the address no longer exists, or `refused`.

**Code hosts.** Put the answer in `result`, and next to it `used` with `cost`, `size`, `remaining` and `resets_at_ms`, if the host tells you about its limit. The exact fields are in [`pulls_host.rs`](../pulls/src/pulls_host.rs). In an error, `data.kind` is `not_found`, `not_signed_in`, `not_allowed`, `rate_limited` with `until_ms`, `unsupported`, `conflict` or `unavailable`. Links must start with `https://` or `http://`. Only translate: the hub decides what is news and when to ask.

## When it fails

The hub starts it again after a delay that grows. After ten failures within ten minutes it is turned off, and the user sees the last problem. Three answers in a row that come too late count as a failure too.
