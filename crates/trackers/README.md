# trackers

Keeps tasks and the issues of any issue tracker in step. Optional: the board is complete without one. The plan is in [003](../../plans/003-projects-and-terminology.md#issue-trackers).

**Owns:** the standard for issue trackers, connections with their keys, and the links between tasks and issues. Tables start with `trackers`.

**Public surface**

| Item | What it does |
|---|---|
| `Tracker`, `Trackers` | The standard: read issues, find those that match a filter, read and write comments, move an issue |
| `Wire`, `pick`, `find_key` | What every connection needs: safe requests, choosing a state, recognising a key |
| `connect_tracker`, `change_tracker`, `disconnect_tracker` | The user's connections. There can be several to the same tracker |
| `add_issue`, `unlink_issue` | Makes a task from an issue or links one that is there, and ends the link |
| `refresh_tracker` | Reads everything again now |
| `overview`, `signed_out` | What can be connected, what is, and which key was refused |
| `Queue`, `TrackersService` | Does one thing at a time for each connection, whatever is most urgent |

**Events**, about `tracker:<id>`: `tracker.changed`, `tracker.removed`. Changes to a task have the events of [tasks](../tasks).

## Who decides

| | |
|---|---|
| Title, text, priority, labels | The issue, unless the task was there first |
| Repository, project, worker, gates | The task |
| State | Whichever side moved. If both did, the task |
| Comments | Both, each copied once. Changing or deleting one later isn't followed. |

## Rules

- **Only a side that moved can move the other.** Both states from the last time they agreed are kept, so nothing goes back and forth. `trackers_sync.rs` decides this without a database.
- **A tracker never stops a worker.** If the issue is over or gone, the user sees it and decides.
- **Nothing is sent twice.** A comment is marked before it is sent. If the answer is lost, the hub looks for the comment first.
- **An old answer doesn't undo a move.** For two minutes, the state from before is ignored.
- **What an agent writes is sent only if the user switched that on.** Agents never see a key and need no login. They change the task, and the hub passes it on.
- **Text from an issue comes from strangers.** It can't choose a repository for certain, and agents see comments marked as from outside.
- **A filter brings in unfinished issues, each only once.** Ending the link or closing the task doesn't bring it back.
- **The key is in the hub's database,** like the secrets of webhooks. No answer, event or log has it. It goes only to the address it was given for, so another address is another connection.
- **Problems stay where they belong.** One issue that can't be read or moved waits longer each time and holds up nothing. A refused key or a reached limit stops the whole connection.

## How often it asks

| Issue | Every |
|---|---|
| Changed in the last 10 minutes | minute |
| Someone works on it | 2 minutes |
| Open | 5 minutes, 15 if nothing changed for a day |
| Finished | hour, for a week |
| New ones that match a filter | 5 minutes |

One request reads up to 50 issues. Asking on its own may use a fifth of the tracker's limit; what the user or an agent does isn't held back.

## Another tracker

Implement `Tracker` in a crate of its own, run `issue_tracker_suite!` from [trackerkit](../trackerkit) against a server that speaks its API, and add it to `built_in_trackers` in the hub.

## Not here yet

Webhooks, creating issues from tasks, pictures and files, choosing a tracker's state for a comment.
