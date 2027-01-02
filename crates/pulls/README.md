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
| `merge_options`, `merge_pull` | What a merge needs and what stands in the way, and merging |
| `set_draft`, `ask_reviewers` | Ready for review or back to a draft, and asking for a review again |
| `AfterMerge` | What else follows from a merge. The hub hands in the one of [tasks](../tasks) |
| `link_pull`, `unlink_pull` | The user's own choice, which is kept |
| `set_pull_news`, `pull_news` | Whether agents get reviews and comments, and failed checks, by themselves. Both are on by default. |
| `pass_on_news` | Tells an agent what was held back |
| `refresh_pull` | Reads one now, for when the user opens it |
| `pull`, `pulls`, `pulls_of`, `pulls_in_project` | Reads, open ones first |
| `check_code_host` | The user wants to know now whether a host works again, instead of after up to half an hour. It doesn't wait for the background's share either. `is_checking` stays true until the host has answered |
| `signed_out` | Code hosts that the user must sign in to first |

**Events:** `pull.changed`, `pull.read`, `pull.linked`, `pull.unlinked` and `pull.asked` about `pull:<id>`, `code_host.changed` about `code-host:<id>`, and `pull_news.changed` about `pull-news`.

## Rules

- **Only what was published decides.** A pull request is an agent's if its newest commit is one the agent published. It also is if it comes from a line the agent published, unless that line was used again by others after a merge.
- **An agent is told once.** Each item is marked as told in the transaction that saves the message. The same check that fails again on the same commit isn't news.
- **Only people with a say are passed on.** On a public repository anyone can comment, also with instructions for an agent. Such comments are shown in apps but not sent to the agent.
- **The user's own reviews and comments are passed on,** unless one of the pull request's agents was working when they were written. Agents use the same account, so those can be the agent's own.
- **`review_requests` says who still has to review an open one,** and `is_own` that it is the user. It isn't in `attention`, because most code hosts let nobody review their own. A team has no name if the host can't say it, and nobody knows whether the user is in it.
- **The user can turn off reviews or failed checks** for all agents. What comes while it is off is held back for good: turning it on again wakes nobody with old news.
- **What was held back** is listed with the pull request, with the reason. The user can pass it on.
- **One queue for each host, one request at a time.** What the user waits for goes first and doesn't count towards the background's share, a fifth of the host's limit.
- **Opening one is asked at once,** next to the queue, because the user waits for it. It counts for the limit, and isn't tried while the host asked to wait. Work in a fork is opened where the fork came from. Repeating it returns the one that is there.
- **Changing and merging is for the user only,** and never a tool of agents. An outside agent's key can't use it either.
- **What stands in the way of a merge is read right before it,** never taken from what is saved. The request names the commit that the user saw (`newer_commit`).
- **A merge never skips a requirement by itself,** also not for an administrator. It takes `skip_requirements` with the ID of each one. If another came up meanwhile, the answer is `requirements_changed`. Conflicts, drafts and anything the host can't name are never skipped. What was skipped stays with the pull request. Between that reading and the merge is a moment in which a host can add a requirement. The commit is fixed, but such a requirement would be skipped too.
- **A merge is saved before it is sent.** A second one is refused while the first can still be on its way. After a lost answer, the next reading finds out what came of it.
- **After a merge everything changes at once.** Agents aren't told, because it was the user. Once an agent has no open pull request left, and exactly the merged work waits for the user's review, its task is done.
- **Deleting the line is a choice** and comes after the merge. If it fails, the merge still counts. Workspaces are never touched.
- **When to ask next is worked out from what is saved** (`next_read`), so a restart changes nothing.
- **A merged chat can be archived by itself,** if the user wants that. Then [agents](../agents) hears that none of its pull requests is open. One that was merged before it was linked doesn't count.
- **A host that asks to wait is not asked at all.** Other hosts go on.

## Not here yet

Writing reviews and answering comments. The standard gets those methods, and capabilities that say which of them a host has, with the features that use them. Webhooks.
