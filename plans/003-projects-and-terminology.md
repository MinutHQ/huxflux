# 003 — Projects and terminology

Status: draft for review. Part of the server rewrite, see [002 — Architecture](./002-server-architecture.md).

These words are used the same way in code, the API, the interface and the docs.

## The whole model

1. **You create a worker and talk to it.** That is all most work needs.
2. **When the work needs more hands, there is a project.** You create one, or a worker does. A worker that starts a project becomes its leader.
3. **The leader starts more workers** and brings their work together.

Everything else is optional and has a default: tasks, gates, budgets and policies can be ignored until they are useful. New features extend these three ideas instead of adding a new kind of agent.

## Terminology

| Term | Meaning | Replaces today |
|---|---|---|
| **Agent** | Has its own conversation, harness and workspace, and persists between turns | Agent, thread agent, fork, task agent |
| **Worker** | An agent doing work, on its own or in a project. Every agent is a worker. | Agent |
| **Project** | Optional. A goal that needs several workers, with its repositories, rules, budget and tasks | New |
| **Leader** | The worker that also plans and delegates. An active project has exactly one. | New |
| **Outside agent** | An agent that lives in another system and works with Huxflux over MCP or A2A. Not one of our workers. | New |
| **Request** | One piece of work asked for by an outside agent, followed over MCP Tasks or A2A | New |
| **Trigger** | An outside event that starts or wakes a worker, with an instruction the user approved | Automation, partly |
| **Task** | A unit of work with a definition of done, dependencies and one assignee | Task |
| **Turn** | One run of an agent, from the message that starts it until it stops | Turn, run |
| **Harness** | The tool that runs an agent, such as Claude or Codex. We avoid "provider", which could also mean a code host or a sandbox service. | Provider |
| **Machine** | Where a runner lives: a laptop, a VM or a sandbox | Implicit |
| **Sandbox** | A machine that Huxflux creates and removes on the user's cloud account | New |
| **Workspace** | An agent's own folder to work in, usually an isolated checkout of a repository. Used in the API and code. Apps show its branch, or its folder if it has no branch. | Worktree, location |
| **Artifact** | Something an agent makes for people to look at, use or review. See [005](./005-artifacts.md). | Output, canvas |
| **Home** | The server an artifact belongs to. It decides who can see it. | New |
| **Push** | Sending an artifact to another server | New |
| **Kind** | What an artifact is and how it is shown, such as Markdown or an iOS simulator | Artifact type |
| **Live session** | A running artifact that people watch and control, such as a simulator | Preview |
| **Version control** | How a workspace tracks changes: Git, another system or a plain folder | Git |
| **Line** | A named line of work in version control: a branch in Git, a bookmark in Jujutsu. Apps show the system's own word. | Branch |
| **Code host** | The service that holds a repository and its pull requests, such as GitHub or GitLab | GitHub |
| **Pull request** | A proposed change on any code host, including a GitLab merge request | PR |
| **Check** | An automated result for one commit, such as a test run | CI |
| **Gate** | A condition for completing or merging a task: a command, a review or the user's approval | New |
| **Policy** | What an agent may do, set per project or by the user's default | Permission mode, partly |
| **Proposal** | What a leader wants to do in a project: goal, tasks, workers and limits. The user approves it as a whole. | New |
| **Needs you** | The one list of everything that waits for the user | New |
| **Grant** | Extra permission the user gave a leader or a worker on its own, usually in conversation | New |

There is one agent type in code. Leader is a role on top of it, not another kind of agent. Child tabs, thread agents and forks become ordinary agents with a "started by" link.

## A worker on its own

**Most work needs no project.** The user creates a worker, picks a repository and writes a message. There is no leader, plan, task or integration branch to deal with.

- The worker has its own workspace and branch, and the user decides what happens to the result.
- The user can run as many separate workers as they like. They don't know about each other.
- What it may do comes from the user's default policy, with the same levels as in a project. The user talks to it directly, so "If told" works the same way.
- It may have gates, such as "tests must pass", without having a task.

It can join a project later: the user adds it to an existing project, or promotes it to leader of a new one. Its conversation and workspace stay. Removing it from a project makes it a worker on its own again.

## Life of a project

```
draft ──start──▶ active ⇄ paused
                   ▲          │
                   └─ closed ◀┘
```

- **The user creates one:** they give a goal and repositories, and pick or create the leader.
- **An agent creates one:** it calls the same command and becomes the leader. The project starts as a draft that the user confirms, unless the user has allowed agents to start projects.
- **A worker becomes one:** the user promotes a worker that has been on its own. It keeps its conversation and becomes the leader.

Pausing stops new turns and lets current ones finish. Closing also stops what runs. It keeps everything, and the user can open the project again. There is no separate state for success or giving up: the tasks show that.

### One proposal before the work starts

The leader reads what it needs, then proposes the goal, the tasks, how many workers, which models, and a budget. The user approves it, changes it or answers in conversation.

- **Approving starts the project** and sets its limits. Within them, the leader doesn't ask again to start workers, except in Supervised projects, where the user approves each one.
- **It is one question, not many.** Supervised and Collaborative projects need it. Autonomous projects start without one if the leader names limits for both workers and tokens.
- **More than was approved needs a new proposal,** showing only what changes.
- **Merging, pull requests and other actions** still follow the policy below.

### What workers run on

The leader picks the harness, model and effort of each worker by its task, such as one harness for backend and a cheap model for docs.

- **It chooses nothing else.** The permission mode and all other settings stay with the user. If the user has set any of these on a worker, only the user can change its harness.
- **The user sets what is possible,** for everything or for one project: which harnesses and models, and a default for workers that nobody chose for. A note such as "Codex for backend, Claude for design" is advice for the leader, and nothing enforces it.
- **Without a choice,** a worker gets the project's default, then the user's, then the harness of its leader.
- **The leader asks for the list when it needs it:** what is allowed and installed on the machine, the models that each harness offers, and which one is at its usage limit. The list is in no tool definition and no message, so it costs nothing otherwise.
- **What isn't possible is refused,** together with that list. Nothing is replaced silently. A model that the hub can't know yet is checked by the machine, and the turn fails if it doesn't exist.
- **Every choice has a short reason,** shown on the worker. A proposal shows what the leader plans to use. The user can change both.
- **After failed checks,** the leader can move a worker to a stronger model or another harness. It keeps its conversation and files. At a usage limit, the user decides.

## Life of a task

```
planned ──▶ ready ──▶ working ──▶ checking ──▶ done
                        ▲  │          │
                        │  ▼          │
                      blocked         │
                        ▲             │
                        └── failed gate returns to working
```

- A task becomes `ready` when the tasks it depends on are done.
- `checking` runs the gates. The hub starts them on the worker's machine and records the result, so a worker cannot declare its own work done. A review gate can be given to the leader, another agent or the user.
- Without gates, the user reviews the work. After five failed checks in a row the task is blocked, so no worker tries forever.
- A check is about one saved revision. If files are unsaved or change meanwhile, it fails and says so.
- Only the user chooses the commands of gates, because they run outside the agent's limits. They can be set once for a project, and count for every task without gates of its own.
- A task that won't be done is `closed`. Tasks that depend on it stay planned and need attention.
- `blocked` always has a reason and names who can unblock it: the leader or the user.

## Tasks as a board

- **Tasks work without a project.** A task belongs to a project or stands alone. Handing a standalone task to a worker starts it.
- **The board shows** state, who works on it, what it waits for, its line, pull request, artifacts and tokens.
- **Two kinds of state.** The task has its own state. "Working", "waiting for you" and "unreachable" come from its agent and are never stored on the task.
- **"Needs you" is a filter on the board** and one list across everything.
- **Comments** can be written by the user and by workers.
- **Agents change tasks through tools,** never through text in their replies.

### Issue trackers

Linear, Jira, GitHub Issues and others are **issue trackers** behind one standard, as plugins. Shared code never names a product.

| Fact | Decided by |
|---|---|
| Title, description, priority, labels | The issue tracker |
| Who works on it, what it waits for, gates, results | Huxflux |
| State | Both. Each tracker state is matched to one of ours, and the user can change the matching. |

- **The user chooses what is brought in:** one issue, or everything that matches a filter.
- **Only linked tasks are written back.** A task gets its link from an issue, or the user links one that is there. A leader's own tasks stay in Huxflux. Creating them in the tracker too comes later.
- **Only a side that moved can move the other,** and if both did, the task decides. So nothing goes back and forth.
- **What we send:** state, a comment with the pull requests when it is done, and what the user writes. Each can be turned off. What agents write is sent only if the user turns it on.
- **The hub asks for changes,** up to 50 issues in one request, more often where someone works. It stays within a budget, like code hosts. Webhooks come later, for hubs that can be reached.
- **Text from an issue is not trusted.** It is given to the worker as the task, but can't change rules or limits.
- **A deleted or closed issue never stops a worker by itself.** The task shows it and the user decides.
- One test suite runs for every tracker. Linear and Jira are built first, since two show whether the standard is neutral.

**Connecting a tracker is optional.** The board is complete without one.

### Agents manage tasks

Every worker gets two tools, `list_tasks` and `save_task`. They count towards the limit for tool definitions.

| | Its own task | Other tasks |
|---|---|---|
| **Worker** | Comment, report blocked, ask for the checks to run | See those in its project, or standalone ones in its repository. Create planned ones. |
| **Leader** | The same | Everything in its project: create, change, order, assign, close |
| **User** | Everything | Everything |

- **A worker can't mark its own task as done.** The gates decide, or the user when there are none.
- **Creating a task never starts a worker** unless a leader or the user assigns it.
- **The same tools work for tasks from a tracker.** The hub sends the change on, so an agent needs no login for it. A worker that wants to create or change an issue there follows the permission rules, which ask by default.
- `list_tasks` returns short lines and the full text only for one task, to save tokens.
- Each change records who made it, and the user can undo it.

## How the leader works

The leader is an agent with extra permissions, using the same commands as any client:

- plan, change and assign tasks
- start, message and stop workers
- read workers' results and changes
- ask the user a question
- merge finished work

**It is woken by events and never polls.** The hub starts a leader turn when finished work is merged or can't be, a worker stops without finishing, something blocks, a budget runs low or the user writes. A failed gate or a conflict goes to the worker instead. Events that arrive close together are delivered in one turn, so ten workers finishing at once do not cost ten turns.

**The hub owns the plan.** Goal, tasks, decisions and results are stored in the project, not only in the leader's conversation. If the leader fails or runs out of context, another agent can take over from the project's state. The user can also change the leader at any time.

**Workers see their task, not the whole project.** A worker gets the goal, its own task, the results it depends on and the project rules. It reports to the leader through its task. In the first version workers cannot start other workers.

**The leader may do tasks itself.** It assigns itself a task like anyone else and works in its own workspace.

## How work comes together

This describes Git. Other version control works the same way where it can merge.

1. The project has one integration branch per repository.
2. Each worker works on its own branch, in its own workspace.
3. When a task's gates pass, its branch is merged into the integration branch, one at a time.
4. A conflict goes back to the worker as part of the same task.
5. Branches move between machines through the repository's Git remote.
6. The integration branch reaches the main branch under the project's policy.

## Names

A name is only a label. Identity is the ID, so nothing breaks when a name changes.

| Moment | Worker's name |
|---|---|
| Created with a task | The task's title |
| Created with a message | The start of the message, at once. Never a random or empty name. |
| The work becomes clear or changes | A name from the naming model |
| The user names it | The user's name, until they turn automatic names on again |

- **The user chooses which harness and model makes names,** for everything, and later per project. It can differ from the worker's. The default is a small model of the worker's harness. "Off" and "the harness's own title" are also choices.
- **The hub asks at fixed moments,** so it never depends on the worker remembering: after the first message, after the first turn, and after a later turn that began with a new instruction. It gets the current name, the user's message and the end of the reply, and answers "keep" or a new name.
- **It is a request of its own.** The worker's conversation and cache aren't touched. Its tokens are shown separately and have a limit. A harness adds instructions of its own, so the real cost is still to be measured.
- **A link is not a name.** A connected tracker gives the ticket's title at once. Otherwise the worker is called "Ticket ABC-123" until its first turn has read it. A name says what is being done, never "Working on" and a link.
- Where the name came from is stored (`message`, `ticket`, `model`, `harness`, `user`, or `task` if it was given with the work). It is never guessed from how the name looks.
- **The folder never moves.** It is named after the ID. Apps show the name.
- **The branch** is named from the worker's name when the workspace is made, with a number if the name is taken. It is renamed once with the first good name, only while it is unpublished and still has the name we gave.
- An agent or the user can rename the branch at any time. The hub sees it and leaves it alone.
- Tests: late title, title after the user renamed, name taken, prefix with and without a slash, published branch, attachment-only and non-Latin messages, harness without titles.

## Choosing a repository

The user can leave the repository out. The first rule that gives one answer wins:

1. The project or the issue tracker's link says which one.
2. The message names a repository, or a file or address that only one has.
3. A **decider** picks from the repositories the user allows, with a probability for each.
4. The user picks. The likeliest are listed first.

- An address or the project's only repository is certain. A name in the text, earlier choices and the decider only make one likely. It is shown with the reason, and whoever starts the worker confirms it by naming it. Otherwise the user is asked. Without the user present, the task waits in "Needs you".
- In a project, the leader chooses and can split a task over several repositories.
- A worker never starts in a guessed repository without showing it. Changing it before there are changes makes a new workspace.
- **A decider is a plugin:** a text, a question and options in, probabilities out. Kev and Jev speak the same API, so one plugin takes an address and an optional key: the user's own Kev, or Jev with an API key. Nothing is bundled.
- **Measure first:** earlier chats in today's Huxflux say which repository each message belonged to. The importer can make a private test set from them, on the user's machine. The limit for "sure enough" comes from that. Until then it is 90%, and the user can change it.

## Several pull requests per worker

A worker has any number of lines and pull requests, over time and at once.

- The hub keeps every line the worker has been on or published, not only the current one, and every pull request found from them.
- This includes extra worktrees the agent makes, stacked pull requests, and other repositories.
- Apps show all of them with their state. The worker needs attention if any of them does.
- Merging one doesn't finish the worker while others are open.
- News, such as a failed check, names the pull request, so the worker knows which line to work on.
- The user can add or remove a link by hand. That choice is kept.
- One that was only mentioned or looked at isn't linked.
- Tests: split into three, a stack, renamed line, branch reused after a merge, a second worktree, a fork, two workers on one line.

## What a leader may do without asking

This depends on the project and on what the user has told the leader. Two things decide it together.

### 1. The project's policy

Each action has one of four levels:

| Level | Meaning |
|---|---|
| **Never** | Not possible, whatever anyone says in chat |
| **Ask** | The user approves each time |
| **If told** | Allowed once the user has said so in the conversation |
| **Always** | No question asked |

Three presets, and each action can be changed:

| Action | Supervised | Collaborative (default) | Autonomous |
|---|---|---|---|
| Start workers, within the approved limits | Ask | Always | Always |
| Merge into the integration branch | Ask | Always | Always |
| Merge into the main branch | Ask | If told | Always |
| Create a paid sandbox | Ask | If told | Always |
| Start a project | Ask | Ask | Always |
| Push an artifact to another server | Ask | Ask | If told |
| Go over the budget | Ask | Ask | Ask |
| Change the policy | Never | Never | Never |

Merging is only covered when it goes through Huxflux. An agent that can use the user's own login for the code host can merge without it, see [agent tools](./004-protocols.md#agent-tools).

### 2. What the user says to the leader

With "If told", ordinary conversation is enough:

> **User:** Looks good. Merge things to main yourself when the tests are green.
> **Leader:** Got it. I'll merge to main when tests pass, for this project.

The leader records this as a grant. The hub accepts it only if:

- it points to a message that the user really sent to this agent or in this project, not a message from a worker or an outside agent, a web page or a tool result
- the policy level for that action is "If told"
- the message is newer than the last time that permission was taken back, so an agent can't use an old message to undo the user's undo
- it names the action, any conditions ("tests pass") and how long it lasts

The hub can prove who wrote the message. It cannot prove that the leader understood it correctly. That is why the policy sets the outer limit, and why every grant appears in the conversation with an undo button. Conditions that name a gate are checked by the hub.

A grant belongs to one agent, in one project or on its own. It doesn't pass to workers or to a new leader. It ends when the policy level is no longer "If told".

The reverse needs no check: when the user says "stop merging" or "ask me first", the leader can always reduce its own permissions.

### Asking

With "Ask", or "If told" without a grant, the hub saves a question for the user and the agent waits. The answer counts once, for exactly what was asked: approving the merge of one commit doesn't approve the next one.

Everything that waits for the user is in **one list, "Needs you"**, across all projects and separate workers: proposals, questions, approvals, blocked tasks and agents that need signing in. Each can be answered there. It is a view of what the hub has already saved, so it can't disagree with the project or the conversation.

### Limits the hub always enforces

Maximum workers, running at once and in total; budget in tokens or time; and which repositories, machines, harnesses and models may be used. At a limit, the project waits and the user is asked. There is no budget in money, because only Claude and Pi report a cost, and with a subscription it isn't what the user pays. Tokens of Pi aren't known, so they can't count.

## Worked example

> "Add dark mode to the web and mobile apps."

1. The user starts a project with two repositories. An agent becomes the leader.
2. The leader reads the code and creates four tasks: colour tokens, web, mobile and screenshots. Web and mobile depend on tokens.
3. It takes the tokens task itself, since the rest depend on it.
4. When tokens is done, the hub makes web and mobile ready. The leader starts two workers, one of them in a cloud sandbox because the user asked for that.
5. The mobile tests fail. The task returns to its worker without waking the leader.
6. Both finish. The hub merges them into the integration branch and wakes the leader once.
7. The user has said "open the PR when you're happy", so the leader opens it and reports back.

## Not in the first version

- Workers that start workers
- Several leaders, or projects inside projects
- Sharing a project between people
