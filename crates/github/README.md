# github

GitHub, following the [code host standard](../../plans/004-protocols.md#code-hosts). It only translates. What counts as news, when to ask and what an agent is told is decided in [pulls](../pulls).

**Public surface**

| Item | What it does |
|---|---|
| `Github` | The code host, for `github.com` or a company's own GitHub |
| `Program` | Sends requests through GitHub's program `gh`, which must be installed and signed in |
| `Connection`, `Ask`, `Method`, `Reply` | For another way to send them |

## Rules

- **Huxflux never sees the token.** `gh` adds it. This also covers the system's keychain, single sign-on and proxies.
- **A list that hasn't changed is free.** The version of the first page is sent along, and GitHub answers 304. The cursor holds that version and the time of the newest change.
- **Details of up to 20 pull requests are one request,** through GraphQL. Its cost depends on the number of lists, so think of that before adding one.
- **Names are in lower case,** because GitHub ignores case and version control doesn't.
- **An unknown word becomes `unknown` or `other`,** with GitHub's word beside it.
- **What may not be read is an error, not missing.** A pull request that looks deleted would be shown as gone.
- **It merges only through `merge-async`,** the one address where GitHub promises to skip no rule unless `bypass_rules` says so. The older `merge` and GraphQL's `mergePullRequest` let an administrator through whatever is missing. A GitHub without the newer address can't merge from here.
- **What stands in the way is worked out here,** from the checks, reviews, branch protection and rulesets, because GitHub tells an administrator only that something does. A rule that GitHub says nothing about is named with that remark. If nothing can be named, it can't be skipped.
- **One in a stack isn't merged,** because GitHub would merge those below it as well.
- **A line is deleted only at the commit that was merged,** which GitHub checks in the same step.
- **A team that is asked for a review has no name here.** Asking for it fails the whole request if the sign-in has no `read:org` right.
- Someone has a say if GitHub calls them owner, member or collaborator. Apps do too, because someone with rights added them.

## Limits

The first answer has the last 50 reviews and comments, the last 30 threads with 20 comments each, and the first 100 checks and 50 people who are asked for a review. The rest, but for those people, is read page by page, up to 30 more for each request of the hub.

## Tests

Nothing reaches GitHub. `tests/support/server.rs` is a GitHub on this computer that counts what each request costs. It can repeat old answers, fail, set limits and stay silent. `tests/day.rs` plays a day of 100 workers and checks that the busiest hour stays within a fifth of the limit.

The stand-in also merges, in the background as the real one does, with an administrator, branch protection, rulesets, a merge queue and stacks. It has the older address too, and lets an administrator through there, so a test fails if it is ever used.

The GraphQL request was checked against GitHub's published schema by hand. Do that again after changing it, with the npm package `@octokit/graphql-schema`.
