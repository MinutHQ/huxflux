# placement

Finds the repository that a task belongs in. The plan is in [003](../../plans/003-projects-and-terminology.md#choosing-a-repository).

**Owns:** the order of the rules. It has no tables. What it finds is saved with the task.

**Public surface**

| Item | What it does |
|---|---|
| `place` | Finds one for a text. Starts and saves nothing. |
| `PlacementService` | Does that for every task that waits for it |
| `routes` | The same for a message, before a worker starts with it |

## Rules

The first one that gives a single answer wins:

| Rule | Result |
|---|---|
| The project works in only one repository | `known` |
| The text has the address or `owner/name` of one | `known` |
| The text has the name of one | `likely` |
| It has an address, but people wrote it in an issue tracker | `likely` |
| The user always chose the same one for tickets of this kind, such as `WEB-…` | `likely` |
| The decider is sure enough | `likely` |
| Otherwise | `ask`, with the likeliest first |

- **`known` can start. `likely` has to be confirmed** by naming it, because a name can be an ordinary word. [Tasks](../tasks) enforces that.
- **Two rules that disagree** don't give an answer.
- **It learns only from the user's own choices,** and reads them from the tasks each time.
- **A decider that doesn't answer** is asked once per round, so other tasks don't wait for it.
