# sandbox

Limits what a program on this machine can reach, as described in [008](../../plans/008-access-and-sandboxes.md). It knows nothing about harnesses or version control. The [runner](../runner) says which folders, hosts and sockets are open.

**Public surface**

| Item | What it does |
|---|---|
| `Tool::check` | Whether this machine can do it, or else what the user has to install or change |
| `Tool::prepare` | Turns a `Restricted` into a command to start. Keep the `Ready` until the program has ended. |
| `Places`, `OnMac` | What can be read and changed, what stays closed in there, and what is replaced. `OnMac` has what a Mac needs instead of replacing. |
| `Rules` | Which hosts can be reached |
| `Credential` | What to add to requests for some hosts, outside of the program |
| `Back`, `Localhost` | Which programs on `localhost` can be reached from another restricted process |
| `Outlet` | The proxy with `Rules` for a program without our limits, which has to use it by itself. `trials` and `is_used` tell whether it does. |
| `Exit` | The ways out of a whole sandbox, for its hub: the proxy with `Rules`, and one to the hub itself |
| `chosen_folder` | Checks a folder that the user named |

## How it works

On Linux, [bubblewrap](https://github.com/containers/bubblewrap) starts [`hux`](../hux) in namespaces of its own, and `hux` starts the program. On macOS, a Seatbelt profile does the same job. See [on a Mac](#on-a-mac).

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
- Programs that make a sandbox themselves, such as a browser, can't do that inside, except where `makes_sandboxes` says so.

## On a Mac

The tests run on GitHub's Macs, with the same attacks as on Linux. Seatbelt can only open and close places. It can't show something else in place of them, and programs share the computer's processes. So there:

- **The harness has to keep conversations apart itself.** `Places::on_mac` closes the real ones, and opens a login by the name of its files. [Which ones can do this](../harness#conversations-on-a-mac).
- **The Keychain is closed,** because it holds the logins of all programs. Only the runner can pass on [the login of the agent's own harness](../harness/README.md#a-login-in-the-keychain).
- Programs see that a closed file exists, but not what is in it.
- The lock of a locked file is the real one. An agent that leaves it behind blocks the others until someone deletes it.
- **A guard ends what an agent leaves running,** also what detached itself. It is `hux`, in the same limits but in a group of its own, and waits for the end of a pipe that the runner holds. So it also works if the runner crashes. Seatbelt lets it end only what has the same limits, and it first checks that it can't signal the runner. What it can't do:
  - An agent can end the guard. Then its programs go on, with the same limits, and the list of running programs still shows them.
  - A program that starts new ones without a break can get one past the guard, because the guard has one try.
  - On Linux, everything ends together with the first program. Here it ends a moment later, when the runner lets go of the pipe.
- **An agent's browser runs next to the limits,** because [it can't run inside](#a-browser-on-a-mac). That is less safe than on Linux.
- Programs inside can't open ports, so there is no `Restricted::back` either.

## Browsers

A browser protects the computer from pages with a sandbox of its own, which needs namespaces. `Restricted::makes_sandboxes` leaves them open. This gives a program more of the kernel to attack, so only the process that runs a [browser for an agent](../pages) has it, never one with an agent in it.

- **`localhost`** is another one in each restricted process. `Restricted::back` lets the runner connect to programs in there, for the agent's browser and for a [preview](../previews) that the user opened: `hux` inside connects out to a socket and waits for the number of a port. So the runner never opens a socket that the agent could have replaced. `Rules::localhost` says where the proxy of the browser leads to.
- **Ubuntu 24.04 and later** has a rule for bubblewrap that forbids this. The rule below allows it, for everything that uses bubblewrap. Put it in place of `/etc/apparmor.d/bwrap-userns-restrict`, and load it with `sudo apparmor_parser --replace`. Agents still can't make namespaces, because Huxflux closes them itself.

```
abi <abi/4.0>,
include <tunables/global>
profile bwrap /usr/bin/bwrap flags=(unconfined) {
  userns,
}
```

- **In our Docker containers there is none,** because it can't have the same safety there. A browser's sandbox needs new namespaces and mounts, and our containers forbid both: no capabilities, no new privileges, and Docker's own rules for system calls. Opening that would open it for the agent in the same container too, and the only other way is `--no-sandbox`. A second container only for the browser could work: it would get the looser rules, and the agent's would stay as it is. That isn't built or tried.

### A browser on a Mac

macOS doesn't let a program in a Seatbelt sandbox make another one, also if the outer one forbids nothing. Chrome protects each page with one of its own, so inside of our limits it doesn't start, except with `--no-sandbox`. That is out of the question. The tests in `browsers_mac.rs` show all of this with the Chrome of GitHub's Macs, so a change in macOS would be noticed.

So there, Chrome runs next to our limits: an ordinary program with a new profile and its own sandbox. `Outlet` is its only way out, and [`pages`](../pages#on-a-mac) has the rest.

| | What is different from Linux |
|---|---|
| **Chrome next to our limits** | Built. One layer less: whoever breaks out of Chrome's own sandbox has all files of the user. That the proxy is the only way out depends on Chrome's settings and not on macOS. |
| **The user's own Chrome** | Built: the user gives the worker a [tab](../chrome). It acts as the user, who allows each site. |
| **A small Linux inside of the Mac** | Not built, and the safer way for later: Apple's virtual machines, with the same limits as on Linux. It needs a Linux system to download and keep up to date, and some memory. |

## Tests

They run a real program that tries to get out, and fail if bubblewrap doesn't work, so nobody takes that for a pass. Those in `browsers.rs` are asked for by name, as [pages](../pages#tests) says, because not every system allows them.
