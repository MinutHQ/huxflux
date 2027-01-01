# Access and sandboxes

What an agent can reach, and where it runs. Agreed on 2026-12-30.

## Two choices

**Where it runs** (`runs_in`)

| Where | How |
|---|---|
| **A machine of the user** (default) | The machine's runner starts it. That can be the user's computer or a server. |
| **Local sandbox** | A container or a microVM on the user's computer, depending on what it has. Apps show which. |
| **Cloud sandbox** | A plugin for each service |

**What it can access there** (`level`)

| | On a machine | In a sandbox |
|---|---|---|
| **Limited** (default) | Its workspace, and the folders, hosts and credentials that the user allows. bubblewrap on Linux and Seatbelt (`sandbox-exec`) on macOS hold the limits. | The sandbox, and the hosts and credentials that the user allows |
| **Full** | Everything that the user's account can | The whole sandbox and the internet. Nothing of the user's computer or own network. |

Both have the same names and the same meaning everywhere in the API. `GET /v1/machines` says for each machine which of them work, and why one doesn't.

- **An agent needs a place that fits.** Limited access to a machine doesn't work in a sandbox, and the other way round. Full access to a machine is also accepted in a sandbox, because there it is less.
- **A sandbox has an access of its own,** chosen when it is made, because all who work in it can reach the same. An agent with full access can work in any sandbox of its kind, and gets what that one has.
- **A sandbox is a machine with its own runner,** local or cloud. Both use the same [sandbox plugins](./004-protocols.md#sandbox-plugins) and the same image.
- **The limits cover the whole harness** and everything it starts, not only its shell commands.
- **Conversations of others are closed** with limited access. On a Mac, [Codex can't do that yet](../crates/harness/README.md#conversations-on-a-mac) without a sign-in for each agent, and `GET /v1/machines` says so.
- **iPhone and Mac apps** can't be built in a Linux sandbox. They need a Mac as the place.
- **A cloud sandbox in which nothing happens is paused** and wakes by itself for new work. Vercel and Modal keep its files. Elsewhere, the hub does. [How](../crates/sandboxes/README.md#paused-while-nothing-happens).
- **A choice that doesn't work here is explained,** such as Linux systems that block bubblewrap. The runner never falls back to fewer limits by itself.

## Access profiles

A named set of limits, chosen per worker or project. It says what limited access allows, and has no effect on full access.

| | Values |
|---|---|
| **Folders** | Which can be read, and which can be changed. The workspace is always included. |
| **Network** | Nothing, listed hosts, or everything |
| **Credentials** | Which services may be used, and for which hosts |

- If a limit can't be enforced somewhere, the app says so before the worker starts.
- An agent can't change its own access, and a leader can't give a worker more than it has itself. See [below](#what-a-leader-can-give).
- Allowed hosts are not watertight: an agent that can reach a code host can send data there.
- The network goes through a proxy outside the sandbox. There is no other way out.

## What a leader can give

**A worker can't reach anything that its leader can't reach.** Neither choice is simply more or less than another: full access to a sandbox has none of the user's files, and limited access to a machine has some of them. So these are compared one by one, and all have to hold:

1. **Place.** A leader on a machine can use any place. A leader in a sandbox can only use the same kind of sandbox.
2. **Files and network.** Full access to a machine covers all folders and networks, and every sandbox. Nothing else covers full access to a machine. Otherwise, each folder and host of the worker must be one that the leader has. Full access to a sandbox counts as the whole internet.
3. **Only one machine.** Full access to a machine doesn't count on another one. The user can start such a worker.
4. **Credentials and the browser.** Full access doesn't include them. The leader must have each one itself. What the user gave to everyone or to the project isn't counted, because the worker has it anyway. A tab in the [user's own Chrome](./009-browser-control.md#the-users-browser) is never passed on: only the user gives it, to one worker with limited access on their computer.
5. **What is real counts.** In a sandbox, everybody can reach what the sandbox can. So for a leader or a worker in one, that is compared, and not only what was chosen for them.

If the leader chooses nothing, the worker gets what its project says. If that is more than the leader has, it gets the most that both allow, out of a few simple choices. If there is none, nothing starts and the answer says why.

Folders and hosts are compared by name. The same folder name on another machine counts as the same folder.

## Credentials, set up once

**API keys and tokens for services** are kept by the hub. The proxy adds them to requests for the allowed hosts, so an agent never sees them. They are saved [encrypted](../crates/store/README.md#secrets). A token with fewer rights limits what the agent can do, such as opening pull requests.

**Harness logins** are different. Anthropic [doesn't allow](https://code.claude.com/docs/en/legal-and-compliance) developers to collect, store or pass on Claude logins. So:

| Where | What the user does |
|---|---|
| On a machine | Nothing. It uses the login on the machine. |
| Local sandboxes | Signs in once, through the harness's own sign-in, in any of them. They share the login and nothing else. Pi and Antigravity can't do that safely, so there it is once per sandbox. |
| Cloud sandboxes | The same, once per cloud account, where the service has a shared disk. Vercel Sandbox has none that several can use at once, so there it is once per sandbox, through a terminal in it. |

- Huxflux connects the folder and never reads it. Copies would get out of step when a login is renewed.
- The agent can read its own login, so the list of hosts matters.
- **Only the login is shared,** never settings, hooks, plugins or conversations, because an agent in one sandbox could then run code in another. [How each harness does it](../crates/docker/README.md#signing-in-once), and what an agent can still do to the others.
- **On a Mac, limited access closes the Keychain,** where Claude keeps its login by default. Another sign-in there would be annoying, so the user approved one narrow exception: when a limited harness asks for its own login, Huxflux passes that entry on, and its renewal back. It reads no other entry and keeps nothing. [How](../crates/harness/README.md#a-login-in-the-keychain).
- **Several accounts** of one harness work on a machine, each with a folder in which the harness signs in itself. Huxflux saves their names and never a login. Sandboxes have one shared login for now. [How](../crates/harness/README.md#several-accounts).
- **To test:** several running agents that share one folder.
- **To ask Anthropic before release,** also about passing on the login in the Keychain, together with the question about subscriptions.

**Agents ask for what is missing. Built.** For plain information, such as an email address, an agent asks a normal question. For a secret, it says what it needs, for which host and why. This appears in "Needs you", and the user answers in a form. The secret goes from there to the hub and is added from outside. The agent hears only that it is ready. The user decides about the hosts and who can use it: this worker, its project or everything. In a sandbox, it is everyone who works there.

| Where the agent runs | What the user can give |
|---|---|
| On a machine, limited | Both kinds. Huxflux on that machine adds the secret. |
| On a machine, full | Only a secret that the agent can read. Nothing is between it and the network. |
| Sandbox, limited or full | Both kinds, if this kind of sandbox can add it from outside. Docker and Vercel can. |

A secret that a program has to read, such as a database password, is a choice of its own. The app says that the agent can read it.

The list of credentials says where each one is used and when an agent last started work with it. Deleting one counts at once, also for programs that are running, unless they could read it.

Huxflux doesn't type a website's login into the agent's browser. The agent could read it there. The user can take over the browser and sign in.

## Checks before a commit

When the user commits from an app, the repository's own checks run first. In Git, these are its `pre-commit` hooks. An agent can have changed them, so they run in the same place as the worker and with the same access, never with more. The user sees what they printed and can commit without them. They end after 5 minutes, or when the user stops them. [Details](../crates/workbench/README.md).

## Order

1. Limited access on Linux and macOS, with profiles for folders and network. **Built.** The macOS part is tested on GitHub's Macs, and what is missing there is in the [sandbox](../crates/sandbox#on-a-mac) crate.
2. The proxy with credentials. **Built.**
3. Local sandbox with Docker. **Built,** for a hub on Linux. The user names the image; there is [an example](../crates/docker/README.md#an-example-image).
4. Local sandbox with [microsandbox](https://github.com/superradcompany/microsandbox). It becomes the preferred one if it holds up.
5. Cloud sandboxes. The standard, [Vercel Sandbox](../crates/plugins/examples/vercel/README.md) and [Modal](../crates/plugins/examples/modal/README.md) are **built,** but never ran against the real services. Then Kubernetes with [Agent Sandbox](https://github.com/kubernetes-sigs/agent-sandbox). The user will say more about the last one. The standard must fit all three before it is stable.

## What the restricted process costs

Measured with 200 starts of a shell on a busy Linux computer: about 20 ms more per start, and less than 0.5 MB more memory per program. Agents take far longer to start and need far more memory, so nobody notices.

## Tests

- Each limit has a test that tries to break it with a real process: reading a private folder, writing outside, reaching a host that isn't allowed, going around the proxy, and changing the profile.
- One suite runs for every kind of sandbox, also those from plugins.
- A credential never appears in the sandbox, a log, a transcript or a command line.
