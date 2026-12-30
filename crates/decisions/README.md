# decisions

Small decisions between fixed options, made by a model that the user connected. The plan is in [003](../../plans/003-projects-and-terminology.md#choosing-a-repository). So far only [placement](../placement) asks.

**Owns:** the standard for deciders and the connection to one. Tables start with `decisions`.

**Public surface**

| Item | What it does |
|---|---|
| `Decider`, `Deciders` | The standard: a text, a question and options in, a probability for each out |
| `ask` | Asks the connected one. Returns the chosen option, or that it isn't sure, or nothing |
| `connect_decider`, `disconnect_decider` | The user's choice. There is one at a time, and none at first. |
| `overview` | What can be connected, what is, and the last problem |

**Events**, about `decider`: `decider.changed`.

## Rules

- **Whoever asks must be able to go on without an answer.** There may be no decider, or it is off, slow or wrong. It gets eight seconds.
- **What counts as sure is decided here,** the same way for every decider: 90%, unless the user chose another limit. Every question also has the option `unsure`.
- **An answer has to fit the question.** Missing, unknown or impossible probabilities make it worthless.
- **The key is in the hub's database,** like the secrets of webhooks. No answer, event or log has it. It is sent only to the address it was given for, so another address needs it again, and only over a protected connection.
- **The text may come from strangers.** It can at most lead to a wrong option, which is why nothing irreversible may follow from an answer alone.

## Another use

Build a `Question` with options that have clear names, call `ask`, and handle all three results. To add a decider, implement `Decider` in a crate of its own and add it to `built_in_deciders` in the hub.
