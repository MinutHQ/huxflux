# runner

Runs agents and their workspaces on one machine: a laptop, a server or a sandbox. It decides nothing about the product, and agents keep working while the hub is away.

**Owns:** agent programs, workspace folders, reporting which line each workspace is on, what was published from it and which files changed, and the buffer of events that the hub may not have saved yet.

**Public surface**

| Item | What it does |
|---|---|
| `Setup` | Where the runner keeps its files, which agents there are, and limits |
| `Runner::open` | Opens the buffer. Its `BufferService` must be running. |
| `Runner::serve` | Talks to the hub over one `Channel` until that connection ends |

## How it fits together

```
hub ⇄ runner_connection ─▶ runner_commands ─▶ runner_agents ─▶ runner_agent (one task per agent)
           ▲                              └─▶ runner_workspaces      │
           └──────────────── runner_buffer (on disk) ◀───────────────┘
```

## Rules

- **Everything the hub hears comes from the buffer,** in order. An event is deleted only when the hub has saved it.
- **A command is done once.** The hub repeats commands. One that is being worked on, or whose result is in the buffer, is ignored.
- **A turn is reported as started before the agent gets the message.** A crash between the two loses the turn, but can't make the agent do the work twice.
- **The list of running turns is made by the buffer itself,** so it always fits the events around it.
- **A turn starts with every setting that the user chose, or fails.** So an agent never works with a looser permission mode than the one chosen. What the agent changes itself during a turn lasts until the turn ends.
- **Leaving a setting to the harness again starts a new program,** because only that goes back to the harness's own choice.
- **Every program gets its own token for the hub's tools,** if the hub has any for the agent. It is made here and only its hash is sent. The program starts once the hub has confirmed that.
- **Tools are offered over MCP or as [`hux`](../hux), never both.** An agent that can't use MCP gets commands, or any agent for which the user chose that. Then the token never leaves the runner: the program gets a socket of its own, which ends with it.
- **An agent hears about `hux` once per program,** in one line after the user's message. Never after a command, which would take it as its argument. That is at the end, so it doesn't break the prompt cache. The transcript shows only what the user wrote.
- **A command of the harness runs only if the program lists it at that moment.** After a start, the runner waits up to 10 seconds for the first list. Without the command the turn fails with `command_not_found`, and the agent gets nothing.
- **The hub hears of the list of commands** when a program starts and when it changes.
- **A change of tools starts a new program** at the next turn, because programs read the list once.
- **Stopping never waits in a queue.** An agent that doesn't stop in time has its program ended.
- **Files of a message are here before the agent gets it,** or the turn fails. An agent sees images if it can, and gets a link to any other file. If it changed its copy, it gets a new one when the file is sent again.
- **Only files of a workspace are sent to the hub,** also through links, and only when the user asks. That costs the agent no tokens.
- **For an artifact, an agent names files and the runner copies them.** It opens every folder from the one above, and follows no link, so the agent can't swap a path in between. A folder leaves out links and hidden files. A hidden file that is named is refused unless the user allows its name. So is a hard link, because it could lead to a file that the agent can't read. A file that changed just now is looked at again a moment later, because a hard link could have been removed in between.
- **A file that a message names with `@` reaches the agent as its path,** from the top of the workspace, in every harness. Some would put the whole file into the prompt without asking, others don't know the `@`. What isn't there stays as it was typed. What leads out of the workspace gets a space after the `@`, so no harness opens it by itself. This goes for every text, also from other agents, a handover or a question.
- **Searching for files opens and downloads nothing.** Searches within two seconds share one list, so a new one doesn't wait for old ones. For a repository without a workspace, the files are those of the version that work would start from.
- **Idle programs are ended** and the conversation continues in a new one. The ten minutes begin when nothing that the agent started runs any more, however long that takes, because with limits it would end too. What counts is what the list of running programs shows for the agent, so the harness's own helpers don't. See [processes](../processes#what-an-agent-keeps-for-itself).
- **Idle agents don't look themselves.** One look at everything serves all of them, and each asks for a new one only just before it ends its program. What the harness itself starts in the few milliseconds after that ends with it.
- **After an hour for an idle agent, a program is `left_running`,** in the list and as a count in the event. Nothing is stopped. The hour begins again after a turn, and when the runner starts.
- **Where the system can't list programs,** as on Windows, an idle program ends after ten minutes whatever runs.
- **What runs is read from the system,** never guessed from output. See [processes](../processes). Everything that an agent, a terminal or a setup script starts gets a mark with its workspace and who it was. The programs of agents themselves, and shells at their prompt, aren't listed.
- **Clients hear of a server within two seconds,** also when it ends. Other programs are told once they ran for 5 seconds, or every command of an agent would be news. The event has only a count and the ports, never a name or command.
- **The hub can connect to a server that somebody started here,** for a [preview](../previews). For each connection it is checked that the same agent or terminal still listens there: with limits through the way into its restricted process, otherwise by asking the system before and after connecting. The hub reads and writes in parts of up to 256 KB. There are at most 96 connections, and all end when the hub is gone.
- **Only what belongs to the workspace that is named can be stopped.** What is left when a workspace is removed is stopped too, because nobody could find it afterwards.
- **When the user is done with a chat, the hub can ask to stop what it left.** That begins once its turn has ended, and leaves open terminals alone. Nothing happens if the chat works again by then.
- **Whether anything still runs** is asked before a sandbox is paused, and rather says yes too often. It also counts what the list above can't assign to anybody: what was started by the runner, carries its mark in the environment, or works in a folder of a workspace. A shell that waits for the user doesn't count. Only Linux can say it so far. A program that gave up its user, its environment and its folder isn't found.
- **A full buffer pauses agents.** Nothing is dropped.
- **An agent is looked up each time it is started,** so one that was just installed works at once.
- **Plugins of the hub can add agents.** They are kept in the runner's folder, so they work without the hub. None replaces one of this machine, and a broken entry is left out.
- **The line of every workspace is always followed,** also of idle ones, by one task that watches, reads and waits. Prepared workspaces get theirs before they are ready.
- **The hub is told about a line once.** What it was told is saved together with the event, so a change while the runner was off is found at the next start.
- A line that can't be read stays as it was. Reading is tried again every 5 seconds, unless the workspace is gone. The same goes for machines that can't watch files.
- **What was published is reported like the line:** the whole list, only when it changed. It is read again after a push, after a change of line and after every turn, because a push to another name changes no file that is watched.
- **A folder that an agent made next to its workspace counts as its work.** Nothing says who made it, so it must have appeared during a turn of that agent. It must also start from the agent's work, or no other agent may have been working in that repository. Otherwise it belongs to nobody.
- **Chats that the user had without the hub** are listed and read by the harness itself, in a program that ends right after. Those in the runner's own folders are left out. A long one goes to the hub in parts of about 4 MB, and what is larger by itself only says so.
- **A question to a model** belongs to no agent. At most two run at once, each in a program of its own and in one folder that stays empty.
- **Files are kept at the start of every turn,** while the agent starts, so that the user can go back. If that takes over 20 seconds, the turn goes on without a copy.
- **Files are watched only where the hub says so,** which is while an app shows them. That survives a restart.
- **A list of changed files is read after a short pause,** at the latest after a second. Only the changed paths are read, and only differences are sent.
- **One read per workspace and three per machine at once.** While the hub is away nothing is read, and then once.
- **A failed read is reported and the list stays.** The next successful one reads everything.
- **Checks before a commit of the user** run as gates do, with the access of the agent in that workspace. If it doesn't work here, nothing is committed.
- **Limited access covers the whole program:** the harness, its adapter and everything that it starts, also gates and questions. If it doesn't work here, or this is another kind of place than the one that was chosen, nothing starts. A change of limits starts a new program.
- **With limits, a harness gets its own folders in the user's home,** as its `needs` say: its login is shared, its conversations are separate for each workspace, and settings that could run something later are closed. On a Mac, [not every harness](../harness#conversations-on-a-mac) can keep conversations apart, and the access of the machine says which. The runner never opens the files in there, and passes on only [a login in the Keychain](#the-login-in-the-keychain).
- **An agent with limits is stopped if the user replaces a file that is closed to it,** such as the settings of a repository that it works in directly. It goes on with the next message.
- **Adapters are installed in a folder that no agent can change,** because `npx` would run what an agent left in its cache.
- **Gates run in the worker's folder,** one check at a time. A command ends with everything it started, at the latest after its time limit. The result names the revision, or says why it can't.
- **Merges run one after the other** and can be repeated, so a restart in between does no harm.
- **Questions need an answer now,** such as what is in a folder. They are never saved or repeated, and end with the connection. At most 256 at once.
- **Before the machine goes away, the hub asks to save the work.** It goes to the hub as a file and is never pushed. Nothing in the workspace changes. For a new workspace with saved work, the runner gets those files from the hub.
- **Files are shown only from inside the workspace,** also through links. Nothing is opened that can block, such as a pipe.
- **A terminal stays when the hub is away.** The last 1 MiB of its output is kept in memory, so an app that comes back continues where it was. There are at most 10 for a workspace and 50 in all.
- **A browser is a tool that the machine offers itself.** Its calls never reach the hub. Without the user's choice, nothing about it is told to the agent, so it costs nothing. If it doesn't work here, the user is told why and the agent works without it. See [pages](../pages).
- **A picture that an agent wants to show** goes to the hub with the tool `publish_artifact`, as if the agent had called it, so the hub's rules and settings decide. The runner only keeps it in memory until the hub has fetched it.
- **The user's own Chrome is used only if they chose it for that agent.** Before each command, the runner asks the hub as the agent what it may use there. See [chrome](../chrome) and [sites](../sites).
- **Clients hear when a browser opens and closes,** also if this runner stopped in between: it says so when it starts again.
- **Pictures of a browser are sent last,** after answers and events, so watching never holds up the work of agents. See [live](../live).
- **A terminal has the limits of the agent,** unless the user chose otherwise for that one. If they don't work here, it doesn't open. It keeps the ones it was opened with when the user changes the agent's.
- **Closing a terminal ends its shell** and tells the rest. With limits, everything ends. Without, a program that ignores this goes on, as in any terminal. All are closed before the workspace is removed.
- Terminals don't work on Windows yet (`not_supported`).
- The user's own folder is never deleted. It is also the only place where work starts from what is there if the download of new commits fails.

## Accounts

[What an account is](../harness/README.md#several-accounts), and how each harness keeps it apart.

- The folders are in `accounts/<id>` of the runner's home, and only the user can open them. They are made when something first needs them.
- **With limits, an agent reaches only the login of its own account.** The conversations without limits and all other accounts are closed. Each workspace has a home of its own for the harness, with the user's settings as links that it can only read.
- Links that an agent put next to its login are removed before each start, so a harness can't be made to save a login elsewhere.
- **Signing in runs the harness's own command in a terminal** that belongs to no workspace. It has no limits, and only the user reaches it. Agents don't see what runs in it.
- **Signing out runs the harness's own command too.** What it prints isn't kept. Nothing is deleted by guessing, so the folder stays.
- In a sandbox, there is only the shared login (`accounts_unsupported`).

## The login in the Keychain

Only for harnesses with limits on a Mac whose entry has `keychain`. [Why, and for which ones](../harness/README.md#a-login-in-the-keychain).

- **The program can't choose the entry.** It sends a name, and the runner looks it up in a fixed list for this harness. It uses its own account name. There is no way to list, delete or make entries, or to name another Keychain.
- **The login passes through memory only.** It is never saved, logged or sent to the hub, and it is in no error. The new value goes to `/usr/bin/security` over its input. That takes only 4,096 characters in one line, and a longer one is refused, because a command line can be seen by other programs.
- **Only a login that is still there is replaced,** so an agent can't bring back one that the user signed out of.
- **Each program has a socket of its own,** and the limits close all others. The stand-in is in a folder that no agent can change.
- If the runner or the Keychain doesn't answer, the harness hears that the Keychain is locked, so it tries again later and keeps its login.

## Files

`Setup::tools_url` is where agents on this machine reach the hub's tools. `Setup::hux` is for those that get them as commands.

`Setup::files` is where the hub keeps files. `Setup::restricted` is what limits agents, from [`sandbox`](../sandbox). `Setup::home` holds `runner.db`, `workspaces/`, `repositories/` that were downloaded, and `notes/` of the version control systems, `files/` that agents received, by workspace, `bin/` with only `hux`, and `sockets/`, which only this user can open. With limits, there are also `adapters/`, `private/` with conversations by workspace, and `restricted/`, which is empty when nothing runs. Only one runner can use it.

With `Setup::blackbox`, reports about its own [crashes](../crashes/README.md) go to the hub once, through the same buffer as everything else. Next to a hub it is missing, because that one finds them in the folder.

## Tests

They use a real hub, real Git and a fake agent that runs as a real program. In `tests/connection.rs` the test plays the hub, message by message.

## Not here yet

- Telling the user that a machine can't watch the line of a workspace. For changed files it does.
- The content of a change as a diff.
- A terminal outside of a workspace, which installing and signing in to agents need.
- Listing processes on Windows (`not_supported`).
