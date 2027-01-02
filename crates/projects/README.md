# projects

A goal with a leader, limits and workers, and how their finished work comes together. The plan is in [003](../../plans/003-projects-and-terminology.md#life-of-a-project).

**Owns:** projects, their proposal, the news for their leader and the order of merges. Tables start with `projects`.

**Public surface**

| Item | What it does |
|---|---|
| `create_project`, `change_project`, `move_project` | The user creates, changes, starts, pauses, closes and reopens one |
| `start_project`, `answer_proposal` | An agent proposes a project or other limits, and the user's answer |
| `set_leader` | Another agent takes over |
| `merge_into` | The leader merges a finished task or its own work |
| `projects`, `project`, `waiting_projects` | What apps show, and those that need the user |
| `ProjectsService` | Follows events, merges finished work and wakes leaders |
| `may_start` | Refuses a task while what it builds on is on its way into the project's line. [tasks](../tasks) asks it at every start, whoever starts it. |
| `tools` | `start_project` for every agent. For leaders: `get_project`, `start_worker`, `message_worker`, `stop_worker`, `merge` and `record_grant`. |

**Events**, all about `project:<id>`: `project.created`, `project.changed`. Read the project again after one about its tasks or agents.

## Rules

- **Every change goes through `save` in `projects_flow.rs`,** which also hands the limits to [agents](../agents). They are enforced there, where every start passes, and not here.
- **`settle` starts the merges that are possible now.** It can run at any time and as often as needed, because doing it again changes nothing.
- **Only `ProjectsService` tells leaders and notices a reached goal,** in one transaction with a check that no event is left to react to. Between the end of a task and the reaction to it, its merge doesn't exist yet, so it would look as if nothing was left. It also makes one message of what happened together.
- **An event and its effects are saved together,** with the number of the event. So after a restart, nothing is lost or done twice.
- **A project is `unread` when the chat with its leader is.** What its workers do doesn't count, only what they need from the user is in "Needs you". It changes with the events about the leader's agent.
- **The leader is woken only if something needs it.** Its own actions, ordinary progress, failed gates and conflicts don't. A finished task waits while others are worked on and nothing can start. As long as news waits, every event is looked at, so none is forgotten. News also waits while it works, and then comes as one message.
- **News counts as told once the leader has received it.** If a message fails, its news goes along with the next one, and never causes another by itself.
- **One merge per repository at a time,** of exactly the version that was checked. Conflicts go back to the worker once the project has room for it.
- **Merges are the leader's,** also when the hub starts them. So the policy and grants of the leader count, with a rule of its own for the project's line.
- **A leader can't approve its own proposal** or raise its limits, whatever the policy says.
- **The goal is reached** when something was done, no task or merge is open, nobody works and the leader has reported. The user is told once. New tasks take it back, and so does a message to the leader or closing. Only the user closes a project.
- **Proposals, used up tokens, missing leaders and reached goals** are in the list of [attention](../attention).
- **What workers run on** is decided in [agents](../agents#what-leaders-can-choose). Here are only the tools and the project's own choices.
- **A new leader gets no grants** of the earlier one, but all news that it had not received.

## Not here yet

Limits on money and time, merging the project's line into the main one as a step of its own, and lines that move between machines: all workers in one repository have to be on one machine.
