# agents

Agents, their turns, queued messages and questions. This is where "is it working?" and "what happens to my message?" are decided.

**Owns:** agents, turns, messages, questions and the transcript. Tables start with `agents`.

**Public surface**

| Item | What it does |
|---|---|
| `create_agent` | Starts a worker with its own workspace. For an agent, the policy decides. |
| `send_message` | Saves a message for the next turn, or puts it into the running one |
| `cancel_message` | Takes a message out of the queue |
| `stop_agent` | Ends the current turn |
| `answer_question` | The user's answer to a question from the agent |
| `AgentsListener` | Handles what runners report about workspaces and agents |
| `agent`, `agents`, `waiting_messages`, `open_questions`, `transcript` | Reads |

**Events**, all about `agent:<id>`: `agent.created`, `message.sent`, `message.changed`, `turn.changed`, `entry.added`, `entry.changed`, `entry.text`, `question.asked`, `question.answered`, `question.withdrawn`.

## Rules

- An agent has at most one active turn. The database enforces it.
- Every change to a turn goes through `next` in `agents_turn.rs`. A report that doesn't fit, such as the end of a turn that has ended, is skipped and recorded.
- `Activity` is worked out from the active turn and the machine's connection. It is never saved, so it can't be out of date.
- When a turn ends, for whatever reason, the next message in the queue starts a new one in the same transaction.
- A message is delivered once the machine confirms it. Until then, it is waiting.
- If a turn ends before the agent received the message that started it, that message is `failed`, or `cancelled` if the user stopped the turn. It is not tried again, or a broken start would repeat forever. Other messages return to the queue.
- Agents can write to the agents they started and to the one that started them. They can stop only those they started.

## Tests

`tests/any_order.rs` plays 150 random games between a user, an agent and a machine that loses its connection and restarts. No message may be lost, repeated or out of order, and an agent that works is never shown as idle. A failure prints the seed and the steps.

## Not here yet

What happens to agents and workspaces when their machine is removed.
