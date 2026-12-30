# docker

Sandboxes as containers, for the standard in [`sandboxes`](../sandboxes). Only the `cli` crate knows this one.

- **No network at all** (`--network none`). The only ways out are sockets in a folder that the container can't change. The caller holds their other ends through `Exits`.
- **No rights:** no capabilities, no new privileges, Docker's own filter for system calls, at most 4096 processes, and the number of the user who runs the hub.
- **Three folders:** its home, which stays when it is stopped, and two that are read-only: the ways out, and Huxflux's own programs. Docker's socket is never among them.
- **Logins are shared, settings aren't.** Each coding agent that allows it has one folder in `/run/logins` that all sandboxes see. See [below](#signing-in-once).
- **The image is the user's.** It needs the coding agents and tools to use in it, and a C library at least as new as the one that Huxflux was built with.

Containers share the system's kernel, so a flaw there opens everything. If the hub runs as root, so do the programs inside, though without its rights.

It works only with a hub on Linux. Docker without root gives files other owners and is untested.

## An example image

The hub's computer builds it with `docker build -t my-agents .`, and `my-agents` is then the name of the image. Leave out what you don't use. CI doesn't build this one.

```dockerfile
FROM node:22-trixie
RUN npm install --global @anthropic-ai/claude-code @openai/codex
```

It has Git, `curl`, certificates and a compiler. Don't add a user, a start command or a login: Huxflux chooses the first two, and an image is no place for the last.

## Signing in once

Open a terminal in any sandbox and use the coding agent's own command, such as `claude auth login` or `codex login --device-auth`. The others then have the login too, also after it is renewed.

| Coding agent | Shared | How |
|---|---|---|
| Claude | Yes | A variable moves only its login. It renews under a lock, so several at once renew once. The variable is [not documented](https://github.com/anthropics/claude-code/issues/79223). |
| Codex | Yes | Its login file is a link. It saves next to the real file. Of several that renew at once, one succeeds and the others read what it saved. |
| Gemini | Yes | A link to its encrypted store, which needs the same host name everywhere. It has no lock, so a run can fail if it reads during a renewal. |
| Pi | **No** | It runs text in its login file as a command if it starts with `!`. One sandbox could run programs in all others. |
| Antigravity | **No** | Nobody has checked where it keeps its login. |

This was tried with a made-up login and service, for Claude 2.1.358, Codex 0.180.0, Gemini 0.74.1 and Pi 1.12.0. A newer version can behave differently. If it stops sharing, the user has to sign in to each sandbox.

**What an agent can do to the others through that folder:** read the login, as it can with its own, sign all of them out, break the file so that they hang or fail, or replace it with the login of another account. That account's owner could then see what the others send, and rules that a company sets for its accounts would apply to them. It can't leave settings, hooks or plugins there: what a coding agent would read next to its login is covered by an empty folder.

If a login gets lost, sign in again in any sandbox. After signing out of Codex or Gemini, open a new terminal first, or the next login is only for that sandbox.

## Tests

- `tests/` checks what Docker is told, with a small program in its place.
- `crates/cli/tests/sandboxes.rs` lets an agent try to get out of a real container. Those tests are ignored where Docker is missing. CI runs them by name, and they fail there if Docker doesn't work.
