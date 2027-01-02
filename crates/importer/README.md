# importer

Moves work from elsewhere to this hub:

- [Chats that the user had with a coding agent](#chats-from-a-coding-agent), such as in a terminal
- What matters from the earlier version of Huxflux, once

The earlier version is `apps/server`: a Node program with its data in `~/huxflux`, or where `HUXFLUX_DIR` says.

**Owns:** which earlier things were imported and what they are here, the last import, and the chats that the user picked. Tables start with `importer`.

**Public surface**

| Item | What it does |
|---|---|
| `preview` | What an import would do now, what stays behind, and what looks odd |
| `start_import` | Starts one. Only the user can. |
| `import` | The last import, and how far it is |
| `ImporterService` | Does the work in the background |
| `Copies`, `Ports` | Where the database is copied to, and where the earlier version could answer |
| `saved_chats` | The chats that a coding agent has on a machine |
| `import_chats`, `imported_chats`, `chat_imports` | Imports the ones that the user picked, and how far that is |
| `leave_out_chats` | Cancels those that wait, and dismisses those that failed |
| `ChatsService` | Does that in the background |
| `routes` | `GET /v1/import/preview`, `GET` and `POST /v1/import`, `GET /v1/machines/{id}/chats`, `GET`, `POST` and `DELETE /v1/import/chats`, and `GET /v1/import/chats/imports` |

**Events:** `import.changed`, about `import`, when one starts and ends, and at each percent. `import.chat_changed`, about `import`, when the user picks a chat, and when it is here or failed. `import.chat_left_out`, about `import`, when the user takes one back.

## Chats from a coding agent

The machine asks the coding agent for its own list, so this works for Claude, Codex and any other that can [list and repeat its chats](../harness/README.md#conversations-from-before). The user picks from that list. [The guide](../hub/GUIDE.md#import-chats-from-a-terminal) shows how a client does it.

- **Importing only reads the original.** It can go on in the terminal, and what is said there later doesn't come here.
- **Nothing is made twice.** The agent's own ID of a chat is saved in the same transaction as the worker. A chat of this hub, or one that came with the earlier version, counts as here already. Once the user deletes the worker, the chat can be imported again.
- **By default, a chat gets a folder and a branch of its own** with the user's next message, and everything is handed over. The branch starts from the one that is checked out where the chat was, or from the newest main one. Changes that aren't committed stay there.
- **With `stay`, it goes on in its own folder** with the coding agent's own session, which then also has what is said here. That needs the top folder of a repository or worktree that no other worker uses. If that changed since the user picked it, it gets its own folder.
- **The repository is added if it isn't here.** It is known by its folder, or by its address in any form. A chat without a repository gets an empty folder.
- **Chats wait for their machine,** and go on after a restart. One that fails says why and doesn't stop the others.
- **All messages have the time of the chat's last change,** because no coding agent says when each was sent.
- **Settings, skills and instructions need no import,** because workers here use those of the coding agent on that machine.

## What the earlier version saves

Everything not listed as imported stays where it is.

### Database, `huxflux.db`

| Table | Imported | How, or why not |
|---|---|---|
| `repos` | Yes | Name, folder and setup script. One that was already added here with that folder is used as it is. The run and archive scripts, preview address, preferences, icon and pool size have no place here. The preview counts these. |
| `agents` | Yes | Each is a worker with its name, coding agent, branch, base, session and who started it. Deleted ones are left out. Status, pin, draft, model, permission mode, port, forks and what it watched are left out: this hub works these out, or the user chooses them for the next turn. |
| `agents.pr` | Yes | As a pull request that the user linked. The hub then reads its state itself. |
| `messages` | Yes | The whole history with thinking, times and senders. Tokens and durations are left out, except how full the session was. Files that were shown are named, and stay in `shared-files`. |
| `tool_calls` | Yes | With input and output. Steps of helpers inside a conversation are left out, as their result is there. |
| `tasks`, `task_dependencies`, `task_comments`, `task_agents` | Yes | Title, text, repository, order of work and comments. Done ones are done. Issue key, parent, status, priority, sprint, assignee and who worked on it go into the text. A task from Jira gets a link to its issue, if the earlier version knew the address. |
| `file_changes` | No | Read again from the folder |
| `terminal_lines`, `terminal_tabs` | No | Only for looking at |
| `agent_ports` | No | Of programs that ended |
| `worktree_pool` | No | Empty worktrees that were made ahead |
| `pr_chat_messages` | No | Workers talk about their pull requests in their own conversation |
| `automations`, `automation_runs`, `automation_skills` | No | Not in this hub yet. Their scripts stay. |
| `claude_usage_samples`, `claude_usage_cache` | No | The hub asks again |
| `wrapped_summaries` | No | This feature is gone, as are Headroom, server icons and feedback |
| `schema_version` | Read | To refuse versions that aren't known |

### Files

| File | Imported | How, or why not |
|---|---|---|
| `settings.json` | In part | The default coding agent, if none is chosen here. The address of Jira is used for the links of tasks. Its token stays behind, because agents use Jira's own tools here. Everything else has other choices here. |
| `config.json`, `connection.json`, `proxy-auth.json` | No | Access of apps and of the relay. The preview says to pair and sign in again. |
| `env` | No | Can hold keys. The preview says that it is there. |
| `server.pid`, `server.port`, `*.log`, `huxflux.db.bak*`, `huxflux-server.sh` and the service of the system | No | Belong to the earlier program |
| `workspaces/` | In place | A worktree that is still there goes on being used where it is |
| `shared-files/`, and attachments in the system's temporary folder | No | They stay where they are |

If all repositories had the same branch prefix, new branches get it here too, unless the user has chosen one.

## Secrets

The earlier version has these: the access token of its apps, the sign-in and key for the relay, the Jira token, and whatever is in `env`. For GitHub it uses the environment or `gh`, as this hub does. None is imported, printed or logged. Conversations are imported as they are, so a key that somebody wrote into one is still in it.

## Rules

- **The earlier data is only read.** The database and its log are copied into the hub's folder, which only the user can read, and only the copy is opened. It is removed afterwards. No worktree, branch or folder is changed, moved or deleted, not even when the user removes the worker here.
- **Never while the earlier version runs.** The hub asks the ports that it uses, and stops if the database changes while it is copied. After an import, a hub that starts and finds it running says so in its log.
- **Nothing is made twice.** Each thing is saved in one transaction together with its earlier ID. So an import can be stopped anywhere, goes on by itself after a restart, and can be started again. What was imported stays as it is now, also if the user removed it here. New messages in a conversation that was imported before aren't added.
- **One thing that can't be imported doesn't stop the others.** It is listed, and the next import tries it again.
- **The hub's own commands do the work,** so their rules hold for everything that is imported.
- **The preview and the import use the same plan,** so they can't disagree.

## Going on with a conversation

A worktree has one worker here, so it goes to the conversation that isn't finished, isn't a thread of another one, and was used last. A finished one doesn't take the repository's own folder. In its folder, a conversation goes on with the coding agent's own session. If that is gone, everything is handed over.

Any other conversation gets a new folder and a new branch with its first message, and everything is handed over. The new branch starts from its old one, if that still exists. Changes that were never committed stay in the old worktree.

## Versions

It reads databases of version 40 and 41. For an older one, start the earlier version once after updating it, which upgrades the data. Newer ones are refused until this crate knows them: a test fails when the earlier version gets another migration.

## Tests

`tests/` makes databases with the earlier version's real migrations, taken from its source. They need no Node. When `apps/server` is deleted, keep a copy of those migrations in the tests for as long as the importer exists.

`cargo test --release -p huxflux-importer --test all -- large --ignored --nocapture` measures 2,000 conversations with 500,000 messages and 250,000 tool calls (607 MB). On four shared cores, the preview took 1 second and the import 18 seconds, with at most 32 MB of memory. The copy needs as much disk space as the database, for as long as it runs.

## Not here yet

- The hub finds an earlier version only on its own computer, and the repositories have to be there too.
- The earlier version doesn't know this hub. If somebody starts it again while this hub runs, nothing stops both from working in the same worktree.
