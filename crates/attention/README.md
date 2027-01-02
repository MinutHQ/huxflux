# attention

"Needs you": one list of everything that waits for the user, over all agents, tasks, projects and pull requests.

**Owns:** only since when each thing waits. The list itself is worked out from what other features have saved, so it can't disagree with them.

**Public surface**

| Item | What it does |
|---|---|
| `needs` | The list, the most urgent first |
| `AttentionService` | Tells clients when the list changes |
| `Changes` | Waits for events after which the list may be different |
| `Answer` | What the user can do, ready to send |
| `routes` | `GET /v1/needs-you` |

**Events:** `needs_you.changed`, about `needs-you`, with the keys that were added and removed.

## Add a source

Write a function in `attention_sources.rs` that reads your feature and returns a `Need` for each thing that waits, and add it to `SOURCES`. A `Need` for an agent gets the agent's name, task and project by itself.

- **The key** stays the same for as long as the thing waits, and is new when it happens again. The IDs of requests and turns are such keys. Notifications depend on this.
- **`answer_at`** is an endpoint of the feature that owns it. Nothing is answered here.
- **`answers`** are usual requests to endpoints that exist, with what the user has to say first as `inputs`. Never put a secret in one. The endpoint checks who may do it. Tests compare each with the description of the API.
- **`since_ms`** comes by itself. It is the time of the last event before the key was seen first, at most a moment later than it began.
- **Your feature publishes an event** when it changes, as every feature does. Nothing else is needed for updates.

## Rules

- **Each thing is listed once.** A question from the worker of a task is a question, with the task in it. A failed worker is a failure, not also a task without a working agent.
- **In a project, the leader takes care of failed workers.** The user sees only the leader's own failures. Questions and approvals always go to the user.
- **A pull request is listed only if no worker takes care of it.** Its workers get the news themselves.
- **Work for an outside agent says whose it is,** in `asked_by`.
- **An agent whose workspace was removed needs nothing.** Its task and pull requests still can.
- **A failed turn stays** until the agent gets another message, is removed, or the user dismisses the failure at `dismiss_at`. [Agents](../agents) remember that. Then the task of that worker doesn't take its place in the list, and the next failure is listed again.
- **A message of a bot or worker to the user stays** until the user writes in that chat or leaves it at `dismiss_at`. What the user asked for is only an unread message, and isn't listed.
- **A bot and a worker that wrote ten messages wait** for the user, who lets them go on or stops them.
- **Strangers can ask to connect,** so that text says what is checked. Only declining is a ready answer. Allowing needs a code and rights.
- **Nothing else can be dismissed.**
- **Reading a chat removes nothing.** What waits for an answer stays until it gets one.

## Tests

`tests/` uses the real features, and plays the machine and the code host.

## Not here yet

Harnesses that need signing in.
