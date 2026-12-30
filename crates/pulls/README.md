# pulls

Pull requests, reviews and checks, for any code host.

**Owns:** which pull request belongs to which agent, what was last read about each, what each agent was told, and when to ask a code host again. Tables start with `pulls`.

**Public surface**

| Item | What it does |
|---|---|
| `CodeHost` | The standard that each code host implements, see [004](../../plans/004-protocols.md#code-hosts) |
| `CodeHosts` | The hosts of this hub. Those of plugins come and go while it runs, and each has its queue only while it is there. |
| `PullsListener` | Hears from machines what was published, after another listener did |
| `PullsService` | Asks the hosts. `Queue` does it one step at a time, for tests |
| `open_pull` | Opens one for the work of a workspace, for the user only |
| `link_pull`, `unlink_pull` | The user's own choice, which is kept |
| `pass_on_news` | Tells an agent what was held back |
| `refresh_pull` | Reads one now, for when the user opens it |
| `pull`, `pulls`, `pulls_of` | Reads |
| `signed_out` | Code hosts that the user must sign in to first |

**Events:** `pull.changed`, `pull.linked`, `pull.unlinked` and `pull.asked` about `pull:<id>`, and `code_host.changed` about `code-host:<id>`.

## Rules

- **Only what was published decides.** A pull request is an agent's if its newest commit is one the agent published. It also is if it comes from a line the agent published, unless that line was used again by others after a merge.
- **An agent is told once.** Each item is marked as told in the transaction that saves the message. The same check that fails again on the same commit isn't news.
- **Only people with a say are passed on.** On a public repository anyone can comment, also with instructions for an agent. Such comments are shown in apps but not sent to the agent.
- **The user's own reviews and comments are passed on,** unless one of the pull request's agents was working when they were written. Agents use the same account, so those can be the agent's own.
- **What was held back** is listed with the pull request, with the reason. The user can pass it on.
- **One queue for each host, one request at a time.** What the user waits for goes first and doesn't count towards the background's share, a fifth of the host's limit.
- **Opening one is asked at once,** next to the queue, because the user waits for it. It counts for the limit, and isn't tried while the host asked to wait. Work in a fork is opened where the fork came from. Repeating it returns the one that is there.
- **When to ask next is worked out from what is saved** (`next_read`), so a restart changes nothing.
- **A host that asks to wait is not asked at all.** Other hosts go on.

## Not here yet

Merging and reviewing. The standard gets those methods, and capabilities that say which of them a host has, with the features that use them. Webhooks.
