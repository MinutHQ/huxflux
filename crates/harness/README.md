# harness

Runs coding agents. Every harness is a program that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP) version 1 over its input and output. Nothing else in Huxflux knows which one is in use.

**Public surface:** `Harness`, `Uses`, `SharedLogin`, `LoginAt`, `ToolsAs`, `Harnesses`, `Session`, `Message`, `AttachedFile`, `Start`, `ToolServer`, `Added`, `Output`, `Ended`, `ask`, `Answer`, `Questions`.

## Add a harness

Add an entry to `src/harnesses.json`. Plugins and the user's settings use the same format, and an entry with a known name replaces that one.

```json
{ "name": "mine", "title": "My agent", "program": "my-agent", "arguments": ["acp"] }
```

If the agent doesn't speak ACP, `program` is a small translator, in any language, and `uses` names the agent. The [official libraries](https://agentclientprotocol.com) do most of the work.

## Agents come from the machine

- Huxflux ships no agents. `install` is the official command, and runs only when the user asks. `Harnesses::installed` finds those on the machine or in the sandbox, and only they are offered. `Harnesses::set_program` is for one that is somewhere else.
- A translator is downloaded when its agent is first used, without the copy of the agent it normally brings.
- The agent signs in with its own command (`sign_in`) and keeps its own credentials. Huxflux never reads, copies or stores them, and needs no API key.

- `shared_login` says how sandboxes can share its login, and only that. Leave it out if the agent would run anything from its login file, or can't keep its settings apart. [What was checked](../docker/README.md#signing-in-once).

## Tools as commands

`"tools": "commands"` in an entry gives that agent the hub's tools as `hux` in its shell, even if it could use MCP.

## Questions

`ask` puts one question to a model in a program of its own, such as what to call some work. `questions` in an entry makes that cheap: `small_models` are words in the names of its small models, and `session` is the `_meta` for a session without the harness's own instructions and tools. If no model fits, it fails rather than use a larger one. What a question really costs with each harness isn't measured yet.

## How it works

- One program runs one conversation. It ends when the `Session` is dropped, and is killed if it doesn't.
- Models, effort and permission modes come from the agent as settings, so there is no list of models here.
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
