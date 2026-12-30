# github

GitHub, following the [code host standard](../../plans/004-protocols.md#code-hosts). It only translates. What counts as news, when to ask and what an agent is told is decided in [pulls](../pulls).

**Public surface**

| Item | What it does |
|---|---|
| `Github` | The code host, for `github.com` or a company's own GitHub |
| `Program` | Sends requests through GitHub's program `gh`, which must be installed and signed in |
| `Connection`, `Ask`, `Reply` | For another way to send them |

## Rules

- **Huxflux never sees the token.** `gh` adds it. This also covers the system's keychain, single sign-on and proxies.
- **A list that hasn't changed is free.** The version of the first page is sent along, and GitHub answers 304. The cursor holds that version and the time of the newest change.
- **Details of up to 20 pull requests are one request,** through GraphQL. Its cost depends on the number of lists, so think of that before adding one.
- **Names are in lower case,** because GitHub ignores case and version control doesn't.
- **An unknown word becomes `unknown` or `other`,** with GitHub's word beside it.
- **What may not be read is an error, not missing.** A pull request that looks deleted would be shown as gone.
- Someone has a say if GitHub calls them owner, member or collaborator. Apps do too, because someone with rights added them.

## Limits

Read are the last 50 reviews, the last 50 comments, the last 30 threads with 20 comments each, and the first 100 checks.

## Tests

Nothing reaches GitHub. `tests/support/server.rs` is a GitHub on this computer that counts what each request costs. It can repeat old answers, fail, set limits and stay silent. `tests/day.rs` plays a day of 100 workers and checks that the busiest hour stays within a fifth of the limit.

The GraphQL request was checked against GitHub's published schema by hand. Do that again after changing it, with the npm package `@octokit/graphql-schema`.
