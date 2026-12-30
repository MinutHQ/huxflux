# agents

Agents, their turns, queued messages and questions. This is where "is it working?" and "what happens to my message?" are decided.

**Owns:** agents, turns, messages, questions and the transcript. Tables start with `agents`.

**Public surface**

| Item | What it does |
|---|---|
| `create_agent` | Starts a worker with its own workspace, and with its first message if there is one. For an agent, the policy decides. |
| `send_message` | Saves a message for the next turn, or puts it into the running one |
| `cancel_message` | Takes a message out of the queue |
| `stop_agent` | Ends the current turn |
| `answer_question` | The user's answer to a question from the agent |
| `answer_approval` | Allows or refuses what an agent asked permission for, and tells the agent |
| `fetch_file` | Gets a file from the agent's machine for the user, without asking the agent |
| `tell_agent` | Passes on news from the hub itself, such as a failed check |
| `rename_agent`, `set_naming` | The user's own name for an agent, and how the others are named |
| `set_settings` | Chooses the model, effort, permission mode and whatever else the harness offers. Only the user can. |
| `AgentsListener` | Handles what runners report about workspaces and agents |
| `agent`, `agents`, `waiting_messages`, `open_questions`, `transcript`, `files`, `settings`, `naming`, `is_active` | Reads |

**Events**, all about `agent:<id>`: `agent.created`, `agent.renamed`, `agent.settings_changed`, `agent.file_changed`, `message.sent`, `message.changed`, `turn.changed`, `entry.added`, `entry.changed`, `entry.text`, `question.asked`, `question.answered`, `question.withdrawn`. `naming.changed` is about `naming`.

## Rules

- An agent has at most one active turn. The database enforces it.
- Every change to a turn goes through `next` in `agents_turn.rs`. A report that doesn't fit, such as the end of a turn that has ended, is skipped and recorded.
- `Activity` is worked out from the active turn and the machine's connection. It is never saved, so it can't be out of date.
- When a turn ends, for whatever reason, the next message in the queue starts a new one in the same transaction.
- A message is delivered once the machine confirms it. Until then, it is waiting.
- If a turn ends before the agent received the message that started it, that message is `failed`, or `cancelled` if the user stopped the turn. It is not tried again, or a broken start would repeat forever. Other messages return to the queue.
- Settings are named and listed by the harness. No name or value is known here. A choice applies from the next turn that is sent, and the turn fails if the harness doesn't accept it.
- The list of settings comes from the running program. Before an agent's first turn, `settings` shows the list of another agent with the same harness and machine and says so.
- A message that tells an agent the user's answer has `approval` set, and one with news has `about`. Both are from the hub, and must never count as the user's own words.
- A message keeps its files, and gives the agent's machine access to them. It can also be only files.
- Images that an agent shows are moved to the [file storage](../files). The transcript has their hash.
- Agents can write to the agents they started and to the one that started them. They can stop only those they started.

## Names

- An agent has a name at once: the one it was given, the start of its first message, or `Ticket ABC-123` if that is only a link. Where it came from is stored.
- A model is then asked at fixed moments: after the first message, after the first turn, and after each later turn with a new message. A message that is only a ticket or a file waits for the first turn. Only the last answer counts.
- It is a request of its own, so the agent's conversation and cache stay as they are. Its tokens are counted in `naming`, with a limit per agent.
- The user's own name stays until they turn automatic names on again.
- The branch is named with the agent. It gets one better name, with the first name from a model, the harness or the user, while it is unpublished. The folder never moves.

## Tests

`tests/any_order.rs` plays 150 random games between a user, an agent and a machine that loses its connection and restarts. No message may be lost, repeated or out of order, and an agent that works is never shown as idle. A failure prints the seed and the steps.

## Not here yet

What happens to agents and workspaces when their machine is removed.
