# Access and sandboxes

What an agent can reach, and where it runs. Agreed on 2026-12-30.

## Four choices

| Where | What the agent can reach | How |
|---|---|---|
| **As you** | Everything the user's account can | No limits |
| **Restricted process** (default) | The folders and hosts the user allows | bubblewrap on Linux, Seatbelt (`sandbox-exec`) on macOS |
| **Local sandbox** | Only what is put into it | A container or a microVM, depending on what the machine has. Apps show which. |
| **Cloud sandbox** | Nothing on the user's computer | A plugin for each service |

- **A sandbox is a machine with its own runner,** local or cloud. Both use the same [sandbox plugins](./004-protocols.md#sandbox-plugins) and the same image.
- **A restricted process is started by the machine's runner.** It also works on the user's own servers.
- **The limits cover the whole harness** and everything it starts, not only its shell commands.
- **iPhone and Mac apps** can't be built in a Linux sandbox. They need the first two choices, on a Mac.
- **A cloud sandbox in which nothing happens is paused** and wakes by itself for new work. Vercel and Modal keep its files. Elsewhere, the hub does. [How](../crates/sandboxes/README.md#paused-while-nothing-happens).
- **A choice that doesn't work here is explained,** such as Linux systems that block bubblewrap. The runner never falls back to fewer limits by itself.

## Access profiles

A named set of limits, chosen per worker or project and used for every choice except "As you".

| | Values |
|---|---|
| **Folders** | Which can be read, and which can be changed. The workspace is always included. |
| **Network** | Nothing, listed hosts, or everything |
| **Credentials** | Which services may be used, and for which hosts |

- If a limit can't be enforced somewhere, the app says so before the worker starts.
- An agent can't change its own profile, and a leader can't give a worker more than it has itself.
- Allowed hosts are not watertight: an agent that can reach a code host can send data there.
- The network goes through a proxy outside the sandbox. There is no other way out.

## Credentials, set up once

**API keys and tokens for services** are kept by the hub. The proxy adds them to requests for the allowed hosts, so an agent never sees them. They are saved [encrypted](../crates/store/README.md#secrets). A token with fewer rights limits what the agent can do, such as opening pull requests.

**Harness logins** are different. Anthropic [doesn't allow](https://code.claude.com/docs/en/legal-and-compliance) developers to collect, store or pass on Claude logins. So:

| Where | What the user does |
|---|---|
| Restricted process | Nothing. It uses the login on the machine. |
| Local sandboxes | Signs in once, through the harness's own sign-in, in any of them. They share the login and nothing else. Pi and Antigravity can't do that safely, so there it is once per sandbox. |
| Cloud sandboxes | The same, once per cloud account, where the service has a shared disk. Vercel Sandbox has none that several can use at once, so there it is once per sandbox, through a terminal in it. |

- Huxflux connects the folder and never reads it. Copies would get out of step when a login is renewed.
- The agent can read its own login, so the list of hosts matters.
- **Only the login is shared,** never settings, hooks, plugins or conversations, because an agent in one sandbox could then run code in another. [How each harness does it](../crates/docker/README.md#signing-in-once), and what an agent can still do to the others.
- **To test:** several running agents that share one folder, and the macOS Keychain from a restricted process.
- **To ask Anthropic before release,** together with the question about subscriptions.

**Agents ask for what is missing. Built.** For plain information, such as an email address, an agent asks a normal question. For a secret, it says what it needs, for which host and why. This appears in "Needs you", and the user answers in a form. The secret goes from there to the hub and is added from outside. The agent hears only that it is ready. The user decides about the hosts and who can use it: this worker, its project or everything. In a sandbox, it is everyone who works there.

| Where the agent runs | What the user can give |
|---|---|
| On the machine, with limits | Both kinds. Huxflux on that machine adds the secret. |
| On the machine, without limits | Only a secret that the agent can read. Nothing is between it and the network. |
| Sandbox | Both kinds, if this kind of sandbox can add it from outside. Docker and Vercel can. |

A secret that a program has to read, such as a database password, is a choice of its own. The app says that the agent can read it.

The list of credentials says where each one is used and when an agent last started work with it. Deleting one counts at once, also for programs that are running, unless they could read it.

Huxflux doesn't type a website's login into the agent's browser. The agent could read it there. The user can take over the browser and sign in.

## Order

1. Restricted process on Linux and macOS, with profiles for folders and network. **Built.** The macOS part has never run.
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
