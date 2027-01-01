# tools

What agents can do in Huxflux, as tools they call. The hub is a server for them that speaks the [Model Context Protocol](https://modelcontextprotocol.io) (MCP). The plan is in [004](../../plans/004-protocols.md#agent-tools).

**Owns:** each agent's role, project and the hash of its token, and the tools that every role is offered. Tables start with `tools_`.

**Public surface**

| Item | What it does |
|---|---|
| `Tool`, `Definition`, `Role` | A tool, and who sees it |
| `Tools`, `offer_tools` | All tools of this hub, saved each time it starts |
| `tool_names` | The tools an agent has now |
| `role`, `roles`, `members` | What an agent is and in which project, the same for all agents at once, and everyone in a project |
| `save_token` | An agent's new token. It replaces the earlier one. |
| `set_role` | For the feature that decides about projects |
| `prepare_call`, `call_tool` | Runs a tool as the agent of a token |
| `turn_tools`, `is_on` | For the feature whose tools these are, when the user doesn't want them |
| `routes` | `/v1/mcp`, which accepts only agents' tokens |
| `McpRequest`, `McpRefusal`, `McpHeaders` | The envelope of MCP messages, also for [outside agents](../connections) |

## Add a tool

Implement `Tool` in the feature that has the command, and add it to `own_tools` in `hub`. `Hub::with_tools` adds others.

- **Pass on `caller`.** Never read who is calling from the arguments, because the agent wrote them.
- **The command asks `authorize`,** not the tool or this crate. So the rule is the same however the command is reached, and an approval is used once. Test each tool with a policy that asks and one that refuses.
- **What takes time belongs in `before_call`,** such as getting files from the agent's machine. It runs before the transaction and changes nothing. Check what it returns again in `call`.
- **Keep the text short.** Every conversation pays for it. A test in `hub` limits what all workers get to about 1,000 tokens.

`is_listed` is for a tool that a program of Huxflux calls as the agent, such as `use_site` of [sites](../sites). Agents aren't told about it, but one can still call it, so it has the same rules as any other.

## Tools of plugins

`add_tools` saves what a [plugin](../plugins/README.md) offers, and to whom. A call asks the user's rules about `use_plugin` first and then goes to `Outside`, after the transaction has ended. They come after the hub's own tools in every list, so adding one keeps the start of the list as it was.

## Rules

- **An agent without tools isn't told about the hub,** so it costs nothing.
- **A tool that the user has turned off costs nothing.** No agent is told about it from its next turn, and calls to it fail at once.
- **A token acts for one agent.** The machine makes it when it starts the agent's program and sends only the hash. The hub never has the token except in a call.
- **A token ends with its agent.** Every call asks whether the agent still has a workspace and a machine, in the same transaction as the work.
- **A tool of another role doesn't exist** for an agent.
- **The answer says what happened.** If the user has to decide, the agent is told that it is waiting, and gets a message once the user has answered.
- **A tool that fails changes nothing.** An approval stays valid for the next attempt.
- **A program can see that a call only waits,** and for what: `_meta` has `huxflux/waiting_for` with the ID of the approval, or the names of gates.
- **The list has a fixed order** and no `instructions`, so it doesn't break the prompt cache.

## Protocol

Versions 2026-07-28 and 2025-11-25, 2025-06-18 and 2025-03-26. Only tools, without streams or sessions. That is little enough that it needs no library.

## Not here yet

Tools for projects and artifacts. Tests use `Knock` from `testkit`.
