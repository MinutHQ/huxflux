# harness

Runs coding agents. Every harness is a program that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP) version 1 over its input and output. Nothing else in Huxflux knows which one is in use.

**Public surface:** `Harness`, `Uses`, `SharedLogin`, `LoginAt`, `Needs`, `OwnFolder`, `Apart`, `Keychain`, `Accounts`, `ToolsAs`, `Harnesses`, `Session`, `Message`, `AttachedFile`, `Start`, `ToolServer`, `Added`, `Output`, `Ended`, `ask`, `Answer`, `Questions`, `Archive`, `SavedConversation`, `SavedConversations`, `Said`.

## Add a harness

Add an entry to `src/harnesses.json`. Plugins and the user's settings use the same format, and an entry with a known name replaces that one.

```json
{ "name": "mine", "title": "My agent", "program": "my-agent", "arguments": ["acp"] }
```

If the agent doesn't speak ACP, `program` is a small translator, in any language, and `uses` names the agent. The [official libraries](https://agentclientprotocol.com) do most of the work.

## Agents come from the machine

- Huxflux ships no agents. `install` is the official command, and runs only when the user asks. `Harnesses::installed` finds those on the machine or in the sandbox, and only they are offered. `Harnesses::set_program` is for one that is somewhere else.
- A translator is downloaded when its agent is first used, without the copy of the agent it normally brings.
- The agent signs in with its own command (`sign_in`) and keeps its own credentials. Huxflux never reads, copies or stores them, and needs no API key. There is [one exception](#a-login-in-the-keychain).

- `shared_login` says how sandboxes can share its login, and only that. Leave it out if the agent would run anything from its login file, or can't keep its settings apart. [What was checked](../docker/README.md#signing-in-once).

## Several accounts

The user can have more than one login for the same agent on one machine. The first is the one that is already there, at its normal place. For each other one, Huxflux makes two folders and never reads what the agent saves in them:

- `{home}` has its conversations, and links to the user's own settings, skills and commands, so these are the same everywhere. What `not_shared` names isn't linked, because it can hold a login.
- `{login}` has only the login. An agent with limits gets this folder and not `{home}`.

`accounts` in the entry says which variables make the agent use them, which files are its login, and how it signs out by itself. Plugins can use it too. Without it, an agent has one account on each machine, and the API says so (`accounts: false`).

| Agent | How | Documented | Signs out by itself |
|---|---|---|---|
| Claude | `CLAUDE_CONFIG_DIR` | Yes. `CLAUDE_SECURESTORAGE_CONFIG_DIR`, which moves only the login, isn't | `claude auth logout` |
| Codex | `CODEX_HOME`, with `auth.json` as a link | Yes, but not the link | `codex logout` |
| Gemini | `GEMINI_CLI_HOME`, with its login in a file | Yes, but the two variables for the file aren't | No |
| Pi | `PI_CODING_AGENT_DIR`, with `auth.json` as a link | Yes, but not the link | No |
| Antigravity | One account. Nobody knows how it could have two. | | |

- This was read in the published programs and tested with made-up logins. Nobody has signed in to a second real account yet.
- Claude keeps the MCP servers that the user added for all projects in the same file as its account. So they aren't in the other accounts, and the user adds them there again.
- A link is replaced if an agent writes a new file in its place. Then the newest login moves to where it belongs before the next start.

## Conversations on a Mac

With limited access, an agent must not open the conversations of the user or of other agents. On Linux, it finds its own folder in place of the real one. On a Mac, nothing can do that, so the harness has to keep them elsewhere itself. `needs.apart` in its entry says how: which variables make it do so, and what it still needs from the real folder. Plugins can use it too.

| Agent | Kept apart | How | New sign-in |
|---|---|---|---|
| Claude | Yes | `CLAUDE_CONFIG_DIR` moves everything to a folder of the workspace, with links to the user's settings. `CLAUDE_SECURESTORAGE_CONFIG_DIR` keeps the login where it is. | No |
| Pi | Yes | `PI_CODING_AGENT_SESSION_DIR` moves only conversations. | No |
| Gemini | Yes | `SANDBOX=sandbox-exec`, which it sets itself in its own sandbox on a Mac, moves conversations to `~/.cache/.gemini`. That leads to a folder of the workspace. | No |
| Codex | **No** | Only `CODEX_HOME` moves conversations, and it moves the login too. The user is told in `warning` of the machine's access. | It would be needed |
| Antigravity | | It only runs without limits. | |

- **Checked** with the published programs of Claude 2.1.358, Pi 1.12.0 and Gemini 0.74.1, on Linux with the same variables and a made-up login: each opened a new conversation and an earlier one, and left the real place alone. Codex was read in its source (December 2026). None has run on a Mac with a real login.
- The second variable of Claude is [not documented](https://github.com/anthropics/claude-code/issues/79223). If it stops working, Claude asks for a sign-in.
- A conversation that began before this, or without limits, is handed over to a new one.
- With Gemini, logins for the user's own MCP servers that are in a file aren't found.
- Like on Linux, they are apart for each workspace. Without limits, nothing is.

## Temporary files on a Mac

With limited access, `/tmp` is closed on a Mac, because all programs share it. `TMPDIR` leads to a folder of the agent's own. For a harness that doesn't use it, `needs.temporary` names the variables that it does use. Claude has `CLAUDE_CODE_TMPDIR`, and without it ends with "EPERM: operation not permitted, open '/tmp/claude-501'".

## A login in the Keychain

On a Mac, limited access closes the Keychain. Huxflux never reads a harness's login, with this one exception that the user approved: **if a harness with limits asks for its own login, the runner gets that entry from the Keychain and gives it to that program, or replaces it when the harness renews it.** It works only for the entries that `keychain` names in the harness's entry. This comes from Huxflux or the user's settings. A plugin can't set it.

- **How:** the harness has to start the system's `security` program through its path. With limits, [`hux`](../hux) is there in its place, and asks the runner through a socket that only this program reaches. [What the runner does](../runner/README.md#the-login-in-the-keychain).
- **The agent can see its own login,** because it runs in the same limits as its harness. That is so on Linux too. Limit the hosts if that matters.
- It can also replace its login, as it can on Linux. It can't delete it or make a new one.

| Agent | Default on a Mac | With limits | Not with limits |
|---|---|---|---|
| Claude | Keychain, through `security` | Works, also an API key | A change of more than about 2,000 characters, such as with many MCP logins |
| Codex | File | Works | Its option to use the Keychain |
| Gemini | File for a Google account | Works | An API key that it saved, which is in the Keychain |
| Pi | File | Works | |

- Codex and Gemini open the Keychain with a library of their own, so nothing can stand in. `closed_login` in their `needs` is told to the user with the machine's access.
- **Checked** in the published programs for the Mac: Claude 2.1.330, 2.1.337 and 2.1.358, Codex 0.180.0, Gemini 0.74.1 and Pi 1.12.0. The names of Claude's entries are not documented. If they change, it asks for a sign-in. Nothing was tried with a real login.

## Tools as commands

`"tools": "commands"` in an entry gives that agent the hub's tools as `hux` in its shell, even if it could use MCP.

## Questions

`ask` puts one question to a model in a program of its own, such as what to call some work. `questions` in an entry makes that cheap: `small_models` are words in the names of its small models, and `session` is the `_meta` for a session without the harness's own instructions and tools. If no model fits, it fails rather than use a larger one. What a question really costs with each harness isn't measured yet.

## Commands

Agents list their commands and skills just after a conversation is open, and again when they change. `Session::commands` has the newest list, and `Output::Commands` says that there is a new one.

- **A message is a command only if `Message::command` says so.** Then it is one text and nothing else, because some agents look for the command in the first block and some in the last. Files are added to it as paths, also images. With a `Message::before`, it is refused.
- **Any other text that starts with `/` or `$` gets a line before it,** also if something invisible comes first. So a path stays a path, and a text from another agent can't run anything.
- `why_left_out` in [`kernel`](../kernel) lists the commands that are never offered or run, each with a reason.
- ACP doesn't say where a command is from. Claude adds `(project)` or `(user)` to its description, which becomes `source`. For any other it is missing.

| Agent | What it lists | Looks for a command in |
|---|---|---|
| Claude | Commands, skills, those of plugins, prompts of MCP servers. The hint is often there. | the last block |
| Codex | A few of its own, and skills as `$name`. No list at all if it is empty. | the first block, in any case, also with a space after the slash |
| Gemini | `memory`, `extensions`, `init`, `restore`, `about`, `help`. No commands from files and no skills. | all text, with `/` or `$` |
| Pi | A few of its own, prompt templates, and skills as `skill:name` | all text |
| OpenCode, not included yet | Its commands and skills, without hints | all text |

Claude was started once without a login or a prompt to see its list. The others were read in their source.

## Conversations from before

`Archive` lists what a harness has saved, also from a terminal, and reads one of them. It asks the harness's own ACP program, so nothing here knows how any of them keeps its files. It has no conversation of its own and sends nothing to a model.

| Agent | Lists | Reads | Needs a login |
|---|---|---|---|
| Claude | Yes | `_session/read`, which doesn't open the conversation | No |
| Codex | Yes, without those of `codex exec` | `_session/read` | Yes, or it says `sign_in_required` |
| Others | If they have `session/list` | `_session/read`, or `session/load` in a program that ends afterwards | |

- Claude's and Codex's programs were run with made-up conversations (January 2027). `_session/read` isn't in ACP yet.
- No harness says when something was said, only when the conversation last changed.
- Codex leaves out commands of conversations in its older format, because it doesn't keep them in its own history either.
- Steps of helpers are left out, as their result is in the conversation. Pictures of the user are only named.

## How it works

- One program runs one conversation. It ends when the `Session` is dropped, and is killed if it doesn't.
- Models, effort and permission modes come from the agent as settings, so there is no list of models here.
- **When a harness makes the conversation shorter,** that is an entry of kind `compaction`, which changes until it is done. Claude and Codex report it, because we say that we read it. Pi 0.0.36 only writes a sentence, which stays one. The tokens before and after are the last context reported before it began, and the one reported right when it was done, if that is smaller. Who started it is known from the message: the user's command `/compact`, or else the harness.
- **Tokens, context, cost and limits** are passed on as `Output`s, each call to a model once. What the harness leaves out stays unknown. If it only has numbers in its answer to a message, `answer_tokens` in its entry says how to read them.
- `Start::tools` is an MCP server for the conversation. Its token goes to the program through its input, never on a command line, and is hidden in what the program says. `Session::takes_tools` tells whether the program can use one.
- `Message::before` is a block before the user's text, such as an earlier conversation.
- `Start::fork_at` starts a new session from an earlier moment of another one, which stays as it is. `Session::cursor` names the end of the last turn, if the agent can do this. If the agent no longer knows that moment, starting fails with `fork_failed`.
- A session that the agent no longer has fails with `session_lost`, when it is opened or when it gets a message.
- An image goes to the model if the agent takes images and it is under 3.75 MB. Any other file is a link to its place on the machine.
- What the agent can do is read from its first answer, never from its name.

## Quirks

- Claude's translator passes the token on through its input too, but needs Claude Code 2.1.326 or newer. An older one fails to start when there are tools. Pi's translator can't use an MCP server over HTTP.
- An agent that offers only the older `modes` of ACP, and no settings, has nothing to choose here.
- An API key in the environment, such as `ANTHROPIC_API_KEY`, can win over a subscription, as in a terminal.
- ACP has no way yet to add a message to a running turn. The adapters for Claude, Codex and Pi share an extension, `_session/steering`. Without it, messages wait for the next turn.
- An agent that can only load a conversation sends all of it again. That is thrown away.
- `testkit` has a fake agent whose messages are scripts. It runs as a real program.
