# workbench

What the user does by hand in a workspace, next to its agent: look at files, use terminals and the agent's browser, see and stop what runs, run the setup script again, commit, push and update. Agents can't use any of it.

**Owns:** no data. The machine of the workspace answers while somebody waits, through `Live` of [machines](../machines/README.md), so nothing here works while it is away (`machine_not_connected`).

**A paused sandbox starts when the user opens something in it.** The answer is then `sandbox_waking`, and for the browser the state `unreachable`. Try again when `sandbox.awake` comes. If its files have to come back from the hub first, the answer is `workspace_not_ready` until `workspace.ready`. The list and the output of terminals, and `GET browser` with `after`, start nothing, because an app that was left open asks for them all the time.

**Public surface:** `routes`, which need `Live` as an `Extension`.

**API**, all under `/v1/workspaces/{id}`, except for those with their whole address:

| Endpoint | What it does |
|---|---|
| `GET folder?path=` | What is in one folder. At most 2000 entries, and `left_out` says how many more there are. |
| `GET file?path=` | A text (the first 1 MiB), an image (up to 4 MiB), or that it can't be shown |
| `GET files?text=&limit=&folders=` | Files whose path has all the words, best first. Without the ignored ones. With `folders`, also folders, which end with a slash. |
| `GET /v1/repositories/{id}/files?machine=&base=&text=&limit=&folders=` | The same before the first message, from the copy on that machine. It can be older than the repository. Without a copy: `no_copy_on_machine`. |
| `GET /v1/repositories/{id}/lines?machine=&text=&limit=&fetch=` | The branches where work can start: the main one first, then the newest. `only_here` says that one was never pushed. They come from the machine's copy, and with `fetch=true` the newest ones are fetched first. |
| `GET /v1/lines?machine=&url=&folder=&text=&limit=` | The same for a repository that isn't added yet, by its address or a folder on a machine |
| `GET terminals`, `POST terminals` | List them, or open one. With `"runs": "run_script"` it starts the repository's run script, or answers `no_run_script`. |
| `GET terminals/{terminal}/output?after=` | What it prints, as Server-Sent Events. The `id` counts bytes, so a client continues where it was. |
| `POST terminals/{terminal}/input`, `…/size` | Type, or say how large it is shown |
| `DELETE terminals/{terminal}` | End it and what runs in it |
| `POST /v1/machines/{id}/sign-in` | Opens a terminal in which a harness signs in to one of its [accounts](../machines/README.md#accounts) |
| `/v1/machines/{id}/terminals…` | The same as for terminals of a workspace, for those |
| `GET browser?after= | The agent's browser: state, address, last action, who has control, and the newest picture |
| `POST browser/control`, `DELETE browser/control` | Take control, or hand it back |
| `POST browser/input` | What the user did: mouse, touch, keys or text |
| `GET /v1/processes?machine=&project=&agent=&workspace=` | What runs on all machines, or only what fits: name, command, who started it, since when, memory, ports, and whether it was left running |
| `DELETE processes/{process}` | Stops it and what it started |
| `POST commit` | Commits everything that isn't ignored, with a `message`, after the repository's checks. `"without_checks": true` leaves them out. |
| `DELETE commit` | Stops these checks. The commit then fails with `checks_stopped`. |
| `POST push` | Sends the line to where the repository came from. Then [`POST /v1/pulls`](../pulls/README.md) opens a pull request. |
| `POST update` | Brings the newest work of the line where the workspace began into it. `with` is `merge` or `rebase`, and by default what the user chose in [`/v1/source-control`](../workspaces/README.md). |
| `POST setup/run` | Runs the setup script of the repository again. [workspaces](../workspaces/README.md) has its state. |

- Links in a workspace are followed only if they stay in it. Others are shown as `closed`.
- **A terminal reaches the same as the agent of the workspace.** An agent can leave a script there that does more than it could do itself, so running that outside of its limits must be the user's own choice: `"reach": "everything"`.
- **A run script is a terminal like any other:** `runs` says which one it is, `ended` whether it has stopped, and closing the terminal stops it. The hub doesn't stop a second one, because two can be useful. So look in the list first, and show the one that is there.
- **A commit first runs the repository's checks,** which are its `pre-commit` hooks. An agent can have written them, so they run where the agent of the workspace does and with the same access. Git itself runs outside with all hooks off, and other hooks never run.
- **Checks may take 5 minutes.** Then they end with everything that they started, as when the user stops them or removes the workspace. They go on if only the app goes away. The codes are `checks_failed`, `checks_took_too_long`, `checks_stopped`, `commit_running`, and `limits_unavailable` if the access doesn't work there. The message has the last 4000 bytes that they printed. Show it, and offer to commit without them.
- **A hook out of the agent's reach fails** and says so, such as one in the user's home for all repositories. It is never left out without a word.
- A push never replaces the work of others. The codes that a button can explain are `nothing_to_commit`, `conflicts`, `operation_unfinished`, `commit_failed`, `behind`, `no_line`, `no_address` and `push_failed`.
- **An update changes nothing if there are conflicts,** and answers `conflicts` with the files, so that an app can offer to ask the agent. Otherwise it answers `updated` or `up_to_date`. The codes that a button can explain are `agent_working`, `unsaved_changes`, `operation_unfinished`, `no_base`, `repository_unreachable`, `too_many_commits` for a long rebase, and `nothing_in_common`.
- **A push after a rebase replaces the line elsewhere,** if everything there was part of that rebase. Otherwise it stays `behind`.
- Requests and Server-Sent Events also work through the relay, where a WebSocket would not.
- Input isn't repeated by itself: a client sends the next piece when the last one was accepted. If a request fails, nobody knows whether the text arrived, so show that instead of sending it again.
- The hub asks for the next piece of output only after the client took the last one, so it keeps nothing in memory.

## What runs

- **Ask once, then on events.** `workspace.processes_changed` has the number of processes and the open ports, for a badge. Ask again for the names if they are shown, and when a machine connects.
- **`missing` lists machines that couldn't answer:** not connected, too slow, or `not_supported`, as on Windows. Say so, instead of showing nothing.
- **What was left running gets a quiet notice in the list.** `left_running` is true once a program has run for an hour while its agent was idle, and `agent_idle_since_ms` says since when. `workspace.processes_changed` comes at that moment, with a count as `left_running`. Nothing is stopped, and it is no push notification and not in "Needs you". The program of the agent stays as long, which can take 250 MB. The user can stop it as any other.
- **`terminal` is there only while that terminal is open,** so it can be a link.
- **`reach` says who can connect to a port:** `closed` (inside the limits or the sandbox), `this_computer` or `network`. A firewall can still stop others.
- **Names and commands can be private.** What looks like a secret is hidden, but no rule finds them all. They are never saved. Agents can't ask: each can already see and stop its own with `ps` and `kill`, so a tool would only cost tokens.
- The codes that a button can explain are `process_not_found`, for one that has ended or belongs elsewhere, and `process_stays`.

## The browser of the agent

- **Ask, show, ask again.** `GET browser` answers at once the first time, and with `after` when something is new or after 5 seconds. A slow client gets fewer pictures, never old ones. Nobody who asks means no pictures.
- **Keep asking while you have control,** or it ends after a minute. So control never stays with a phone that lost its connection.
- **The events** `workspace.browser_opened` and `workspace.browser_closed` say when it is worth asking. They hold no address or picture, because events are kept. Ask once at the start, because the hub doesn't keep whether one is open.
- **Positions** are in the `width` and `height` of the picture, whatever size it is shown in.
- **A phone** sends `touch` for fingers and `text` for its keyboard. Enter and Backspace are `key_down` and `key_up`.
- **Go somewhere** with `open`, `back`, `accept` and `dismiss`, each alone in its request. The answer comes when it has begun, and the next picture shows the result, also if the address was refused. `dialog` says what the page asks, because no picture does.
- **States** are `starting`, `running`, `unreachable`, `stopped` and `failed`, with a `reason` to show. If there is none open, wait for the event.
- **Only the user's clients can watch,** because a screen can show private things. Agents can't, and nothing of it is saved.
- **What the user types never reaches the agent, an event or a log.** The agent does see the page afterwards, and stays signed in there. Apps should say so before somebody types a password. See [pages](../pages#what-the-user-sees-and-does).
- The codes that a button can explain are `not_in_control`, `screen_busy`, `screen_not_ready` and `too_many_viewers`.

Measured on one computer with real programs, relay and encryption included: 28 ms from a click to the picture that shows it, and 83 ms if the way to the relay and back takes 50 ms. A simple page is 7 KB for each change. One where everything moves is 1 MB a second. With four viewers of such a page, a turn takes 53 ms instead of 51 ms.
