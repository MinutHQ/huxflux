# tasks

Tasks, what they wait for, the gates that decide when they are done, and the board. The plan is in [003](../../plans/003-projects-and-terminology.md#life-of-a-task).

**Owns:** tasks, dependencies, checks, comments and the history of each task. Tables start with `tasks`.

**Public surface**

| Item | What it does |
|---|---|
| `create_task`, `change_task`, `order_task`, `comment_task` | Plan. Creating one never starts a worker. |
| `assign_task` | Gives a task to a new or existing worker, which starts on it. `MayStart` can refuse for a reason outside of tasks, and the hub hands in the one of [projects](../projects). |
| `check_task`, `review_task` | Work is reported finished, and the user's answer to it |
| `block_task`, `continue_task` | It can't go on, and the solution |
| `finish_task`, `close_task`, `reopen_task` | The user says it is done, it won't be done, it is open again |
| `return_task` | Done work can't be used as it is, such as after a conflict, so its worker goes on |
| `set_project_gates`, `project_gates` | The gates of tasks in a project that have none of their own |
| `undecided`, `settle_repository` | Tasks that wait for a repository, and what [placement](../placement) found |
| `undo_change` | Puts back the title, text, repository, dependencies or gates |
| `follow_issue`, `comment_as`, `task_now`, `comments_after` | What [trackers](../trackers) needs to keep a task and its issue in step |
| `go_on_with_task` | The issue is over, but the user wants the work to go on |
| `tasks`, `finished_tasks`, `task` | The board, older tasks and one task in full |
| `passed_gates` | The gates that passed for exactly one revision, as the policy needs them |
| `TasksListener` | Handles results of gates, and passes everything else on |
| `tools` | `list_tasks` and `save_task` for agents |

**Events**, all about `task:<id>`: `task.created`, `task.changed`, `task.moved`, `task.check_changed`, `task.comment_added`.

## Rules

- **Every change goes through `change` in `tasks_flow.rs`,** and every step through `next` in `tasks_state.rs`. So nothing changes without history and an event.
- **Never saved, always worked out:** whether an open task is ready, what its worker does, and whether the user is needed. Apps read a task again after an event about its worker (`agent:<id>`).
- **A worker has one task at a time.** The database enforces it. Once the task has ended, it is an ordinary worker again, with fewer tools.
- **The limits of a project** are checked by [agents](../agents) before a task is assigned.
- **Only gates or the user make a task done.** Without gates, the user reviews the work.
- **A check is about one revision.** Unsaved work isn't checked, and files that change meanwhile make the result worthless. Gates that change later apply to the next check.
- **Tasks without gates have those of their project.** The user sets them once, and they count from the next check on.
- **Only the user chooses gates.** They run on the worker's machine, outside any limits of the agent.
- **A gate can want to see an artifact.** What counts is what the worker published since it got the task, and after the user last sent the work back. Then something new is needed, unless the user says with `artifacts_are_fine` that the old ones are still right. The check keeps the exact versions, so a later one changes nothing about the review.
- **A screenshot of the worker's browser** counts like any other artifact, as the kind `image`. The worker takes it with `hux browser show`.
- **A failed gate is a message to the worker.** After five failures in a row, or if the gates can't run, the task is blocked instead.
- **Nobody starts in a guess.** If the hub only found a likely repository, whoever assigns the task has to name it. What follows from a fact or what the user chose needs no name.
- **Another text, another choice:** the hub looks again, unless the user chose. An answer about the old text is ignored.
- **The user can move a worker** to another repository until there are changes. Only leaders choose repositories besides the user.
- **An issue never takes a task from its worker.** If it is done, closed or deleted, the task asks the user. While they are linked, the title and text are changed in the issue tracker.
- **Words from an issue tracker are marked** on every line that an agent gets, because anyone may have written them. An address in them is only a hint for the repository.
- **Late results do nothing.** A check that the task has left is `stopped`.
- **A block names who solves it:** the leader in a project, otherwise the user. A worker can end only its own.
- **Who may do what** is in `tasks_access.rs`. A task that an agent can't see seems not to exist.
- **Agents use numbers** such as `#12`, because IDs cost more tokens. An agent assigns in a call of its own, since that can wait for the user and is then repeated.

## Not here yet

Reviews by a leader or another agent, results of earlier tasks in the first message, pull requests and tokens on the board. An earlier worker isn't stopped when its task is given to someone else or closed.
