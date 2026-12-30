# sandbox

Limits what a program on this machine can reach, as described in [008](../../plans/008-access-and-sandboxes.md). It knows nothing about harnesses or version control. The [runner](../runner) says which folders, hosts and sockets are open.

**Public surface**

| Item | What it does |
|---|---|
| `Tool::check` | Whether this machine can do it, or else what the user has to install or change |
| `Tool::prepare` | Turns a `Restricted` into a command to start. Keep the `Ready` until the program has ended. |
| `Places` | What can be read and changed, what stays closed in there, and what is replaced |
| `Rules` | Which hosts can be reached |
| `Credential` | What to add to requests for some hosts, outside of the program |
| `Exit` | The ways out of a whole sandbox, for its hub: the proxy with `Rules`, and one to the hub itself |
| `chosen_folder` | Checks a folder that the user named |

## How it works

On Linux, [bubblewrap](https://github.com/containers/bubblewrap) starts [`hux`](../hux) in namespaces of its own, and `hux` starts the program. On macOS, a Seatbelt profile does the same job. **The profile has never run on a Mac:** only its text is tested.

- **Files:** the program sees the system's programs, what `Places` opens, and an empty home folder and `/tmp` that are deleted afterwards.
- **Network:** it has none. `hux` opens one port inside that leads to a proxy outside, through a socket. Going around the proxy leads nowhere, also for DNS and plain addresses.
- **The proxy** looks up names itself and checks the address too, so a name can't lead into the user's own network. The hub is always closed, except for the agent's own tools.
- **Credentials** are added by the proxy, for which it opens the encrypted connection to that host. The program gets certificates to trust that exist only for it, and their key is never written down. All other connections stay closed to the proxy, and always the one to the harness's own service.
- **Processes:** it sees only its own. When it ends, everything that it started ends.
- **Environment:** only what `Restricted` names. Huxflux's own is never passed on.

## Rules

- **Closed places win.** Something can be closed inside a folder that is open. If it doesn't exist yet, an empty one is made, or the program could make it and fill it with what runs later without limits.
- **A file in a closed folder can be locked** if `Places::locked` says so. The program gets a folder of its own there with the real, closed entries in it, and a copy of that file which follows the real one.
- **A link in a closed place is refused,** because the program could make it lead elsewhere.
- **If someone outside replaces something closed, the program ends.** On Linux, the new file would be open, and many programs save by replacing. An agent that waits for this has a few milliseconds before it is killed.
- **A limit that doesn't work is an error.** Nothing here ever starts a program with fewer.

## What it doesn't do

- An open host can receive anything that the program can read.
- A service that repeats a request in its answer shows the credential.
- Connections with a credential speak HTTP/1.1 only, without WebSockets. Programs with a fixed list of certificates, such as Java's, don't trust them.
- There is no limit on processor time, memory or disk.
- It shares the system's kernel. A flaw there opens everything. Sandboxes with a kernel of their own are for that.
- Programs that make a sandbox themselves, such as a browser, can't do that inside.

## Tests

They run a real program that tries to get out, and fail if bubblewrap doesn't work, so nobody takes that for a pass.
