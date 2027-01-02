# Write a plugin

A plugin is a folder with a `plugin.toml` and a program in any language. The hub starts the program and talks to it over its input and output. Copy one of the examples to begin:

- [`examples/notes`](./examples/notes): two tools for agents, in TypeScript without a build step.
- [`examples/ntfy`](./examples/ntfy): a way to send notifications, in Python.
- [`examples/gitlab`](./examples/gitlab): a whole code host, in TypeScript without a build step or any dependency.
- [`examples/vercel`](./examples/vercel): sandboxes at a cloud service, the same way.
- [`examples/modal`](./examples/modal): the same with the service's own package, locked and installed next to it.

**Packages that you need belong into your folder**, with versions that are locked. The hub copies them with the rest and never installs anything, so ship them, or tell the user the one command that gets them without running their scripts. All of it together can have 50,000 files with 500 MB.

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

[about_secrets]              # how the user gets them, shown where they enter them
ACME_KEY = "Create one at {address}/keys. It needs only the right to read."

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
address = "https://code.acme.dev"   # may have a port and a path. Needs no entry in `network`
self_hosted = true           # the user can give the address of their own one
name = "Acme Code"
pull = "merge request"
pull_path = "/{repository}/-/merge_requests/{number}"
can_open = true
has_drafts = true
can_set_draft = true         # these are all false without a line
can_ask_reviewers = true
can_merge = true
can_skip_requirements = true # only with everything under "Merging" below
can_delete_line = true
details_at_once = 4          # up to 20. Fewer if each pull request takes requests of its own

[sandboxes]
name = "Acme Cloud"
can = ["chosen_hosts", "hidden_credentials"]   # see below. What is missing is told to the user
longest_minutes = 1440       # the most that the service lets one run
```

A plugin that only adds coding agents needs no `[server]`.

## What it can reach

Only this. On Linux the operating system holds it to that. On macOS it should too, but nobody has tried yet. Where it isn't possible, the plugin doesn't start.

- **Its own files,** which it can't change. It runs in that folder.
- **One folder to write in,** given as `data` when it starts. It stays when the plugin is updated.
- **The folders and hosts in its permissions.** The network goes through a proxy, which `HTTPS_PROXY` names. Most HTTP libraries use it by themselves. Node does from version 22.21, because `NODE_USE_ENV_PROXY=1` is set. A package that finds the proxy by itself, such as gRPC's, then asks the proxy for the proxy. [`examples/modal/main.ts`](./examples/modal/main.ts) shows the way out.
- **Its code host,** also if the user gives another address.
- **Its secrets,** as environment variables. They are deleted when the address of its code host changes, so a key never goes to another one.

It can't reach the hub's address, other plugins or anything else of the user. An update that asks for more waits until the user approves it.

## Messages

[JSON-RPC 2.0](https://www.jsonrpc.org/specification), one message on each line, at most 8 MB. Only answers belong in the output. What you write to the error output is shown to the user if the plugin fails.

Several requests can arrive before you have answered the first. Answer in any order. Refuse a method that you don't know with code `-32601`. End when your input ends. A message without an `id` needs no answer: `cancel` has the `id` of a request that nobody waits for any more.

| Method | You get | You answer |
|---|---|---|
| `initialize` | `protocol`, `id`, `data`, and `code_host` with its `address` | `{"protocol": 1, "id": "acme.notes"}` within 20 seconds |
| `tools/call` | `name`, `arguments`, `agent`, `project` | `{"text": "…"}` within 80 seconds |
| `notifications/send` | `id`, `address`, `content` | `{}` within 7 seconds |
| `code_host/repository` | `repository` | `name`, `parent`, `main_line` |
| `code_host/changes` | `repository`, `cursor` | `pulls`, `cursor`, `is_complete` |
| `code_host/details` | `repository`, `numbers` | a list, without those that don't exist |
| `sandboxes/check` | | `{}`, or an error that says what the user can do |
| `sandboxes/list` | | `sandboxes`, each with `id`, `is_running` and `since_ms` or `null` |
| `sandboxes/start` | see below | `{}` within 5 minutes |
| `sandboxes/stop`, `sandboxes/remove` | `id` | `{}` within a minute, also if there is none |
| `code_host/open` | `repository`, `pull` | the pull request, also if there was one already |
| `code_host/set_draft` | `repository`, `number`, `draft` | the pull request, also if it is that already |
| `code_host/ask_reviewers` | `repository`, `number`, `names` | `null` |
| `code_host/merge_state` | `repository`, `number` | see below |
| `code_host/merge` | `repository`, `number`, `order` | `"merged"`, `"queued"` or `{"pending": "…"}` |
| `code_host/merging` | `repository`, `number`, `ticket` with your text from `pending` | the same |
| `code_host/delete_line` | `repository`, `line`, `commit` | `null`, also if it is gone |

**Tools.** Check the arguments yourself, because an agent wrote them. An error's message goes to the agent, so say what to do instead. The user's rules decide before you are called.

**Notifications.** `content.action` is `show`, with a `title` and `text`, or `take_back`. The same `id` can arrive twice. In an error, `data.kind` says what to do next: `later` to try again, with `after_ms` if you know when, `gone` if the address no longer exists, or `refused`.

**Sandboxes.** Every request also has `mark`, which tells this hub from others on the same account. Put it into the name or a label of everything you make, and list only what has it. Every request can come twice, also while an earlier try is only half done.

`sandboxes/start` gets:

| Field | What to do with it |
|---|---|
| `id`, `name` | Name the machine after the `id`, so that there is never a second one. `name` is for people |
| `image` | What it starts from |
| `ends_at_ms` | Have the service end it soon after this. The hub may be away by then |
| `network` | The only hosts that it may reach, or `null` for all. The service has to hold this, never a program inside |
| `credentials` | `hosts`, `header` and `value`. The service adds them to requests, outside of the sandbox. Never put one inside, or into a label |
| `environment` | Variables for the script |
| `programs`, `version` | A folder with `huxflux` and `hux`, which you may read. Put both on the machine, but not again if it has this `version` |
| `code` | Goes into the file `code` next to them, which only its user can read. If it is `null`, the runner there still has its token |
| `script` | Goes into the file `run.sh` next to them. Run it in the background, also after a `null` code if nothing runs yet. It ends the one before |

Before a stop, the hub saves unfinished work. That can take minutes, so give the service a few more than `ends_at_ms`, and subtract them from what you say in `longest_minutes`.

If one runs already, change its limits and its end without ending it. If the limits can't be changed, end it.

`can` says what your service holds: `chosen_hosts`, `chosen_ports`, `hidden_credentials`, `kept_files` if files are still there after a stop, and `shared_logins`. The hub stops a sandbox while nothing happens in it, and starts it again later with a new `code`. Without `kept_files`, it saves the unfinished work before and brings it back after the start, so an empty machine is right. Ignored files are lost then, and the agents have to read their conversations again. If the service stopped or started one but could not keep the files of the last run, do the rest and then answer with an error whose `data.kind` is `files_lost`. The hub tells the user. It repeats every other failed stop until it works, also when the sandbox has ended. Never claim more: the hub believes it, and users rely on it. **If any part of the list can't be read, answer with an error.** The hub takes what is missing for gone.

**Code hosts.** Put the answer in `result`, and next to it `used` with `cost`, `size`, `remaining` and `resets_at_ms`, if the host tells you about its limit. The exact fields are in [`pulls_host.rs`](../pulls/src/pulls_host.rs). In an error, `data.kind` is `not_found`, `not_signed_in`, `not_allowed`, `rate_limited` with `until_ms`, `unsupported`, `conflict`, `newer_commit` or `unavailable`. Links must start with `https://` or `http://`. Only translate: the hub decides what is news and when to ask.

The hub asks one question at a time. `code_host/changes` is asked most often, so make it cheap when nothing changed, and return only what did. `cursor` is yours: put into it what you need for that, and start again if you can't read it. Also put `used` into an error's `data`. If the limit can't be read, leave `used` out.

**Merging.** `merge_state` has the `summary` of the pull request, `methods` (`merge`, `squash`, `rebase`) and the `usual` one, `is_queued`, `deletes_line` if the host does that by itself, `may_skip` and `blockers`. The fields are in [`pulls_blockers.rs`](../pulls/src/pulls_blockers.rs).

- **`blockers` are everything that stands in the way,** each with a `reason`, a `name` that tells it apart from others with the same reason, a `note` in a whole sentence, and `can_skip`. List them also if this user could go past them. One that you leave out is skipped without the user knowing. If you know that something is missing but not what, add one with the reason `other` and without `can_skip`.
- **Merge exactly `order.commit`,** and answer with `newer_commit` if there is a newer one.
- **Skip nothing while `order.skip_requirements` is `false`,** even if the user has every right. Many hosts let administrators through by default. If yours can't be told not to, answer with `unsupported`.
- **Only set `can_skip_requirements`** if your host says who may, in `may_skip`.
- **`order.joins_queue`** is true if you had a blocker with the reason `merge_queue`. Then put it into the queue.
- **An answer can be lost.** The hub asks again, so a second `merge` for the same commit answers with what became of the first.

Huxflux's tests for code hosts are in [`hostkit`](../hostkit/README.md). GitHub and GitLab pass the same ones.

## When it fails

The hub starts it again after a delay that grows. After ten failures within ten minutes it is turned off, and the user sees the last problem. Three answers in a row that come too late count as a failure too.
