# Browser control

Agents open pages, click, type and look, so that they can test what they build. Agreed on 2026-12-30. Steps 1 and 3 are built, on Linux, and the server's part of step 2.

## Two browsers

| | The machine's browser | The user's browser |
|---|---|---|
| **Where** | On the machine or in the sandbox where the agent runs | The Chrome that the user has open |
| **When** | Always the default | Only if the agent runs on the same computer as that Chrome |
| **For** | Testing, also on `localhost` | Pages where the user is signed in |
| **Signed in** | No. Each worker has its own empty profile | As the user |
| **Who sees it** | Every client, through the hub | The user, in their own window |

- **An agent on another machine never gets the user's browser.** So a taken over server or sandbox that runs agents can't use the user's logins.
- **An agent uses the machine's browser unless the user chose otherwise** for that worker.

## The machine's browser

- **The runner owns it.** It starts the browser at the first command, one for each worker, and closes it when it isn't used, with the workspace, or when the runner stops. Nothing is left behind.
- **It uses a Chromium or Chrome that is installed.** Nothing is bundled. If there is none, the user gets the command that installs one. Later, "Set up" does it after a click, and sandbox images have one.
- **It has the network of its worker,** in a restricted process of its own with only its profile folder, see [below](#chromium-inside-our-limits).
- **A page is not trusted.** What it says is information for the agent, never permission.

**Clients show it as a [live session](./005-artifacts.md#live-sessions):** a moving picture, the address, and the last action of the agent. The user can take over, and the agent waits until they hand back. A phone, a desktop app and a cloud agent need nothing different. The picture is sent only while someone watches.

The desktop app doesn't use its own web view for this. On macOS that is Apple's engine, which agents can't control in the usual way, and it isn't on the machine of the agent.

### Chromium inside our limits

Tried once on 2026-12-30: headless Chromium in the restricted process on Linux, with bubblewrap, as an ordinary user in there. Not tried: macOS, a screen, long use, and Chromium started by root.

| | Our limits as they are | Our limits, but programs may make namespaces |
|---|---|---|
| **Chromium with its own sandbox** | Doesn't start: "No usable sandbox" | Works |
| **Chromium with `--no-sandbox`** | Works | Works |

Wherever it started, the page:

- reached a program of the same worker on `localhost`;
- reached an allowed host, only through the proxy outside. Chromium found the proxy by itself, from the environment;
- didn't reach a refused host, or a name that isn't allowed. The refused server saw no connection;
- found no address over WebRTC, and nothing arrived at the server that it was told to ask. There is no network inside that it could use, and this doesn't depend on a setting of Chromium.

**Decided: the browser gets a restricted process of its own.** Namespaces are open there, because a program with them has more of the kernel to attack and could hide what is read-only, so no worker gets them. A bad page meets both sandboxes and none of the worker's files. We didn't choose `--no-sandbox` inside the worker's limits, where a page that breaks out gets what the worker has, or open namespaces for every worker.

It has another `localhost`, so the runner passes connections on to the worker's programs, and to nobody else's.

Tested from inside, by a page and by a program that stands for a browser that a page broke out of:

| | Page | Broken out |
|---|---|---|
| **The worker's own programs on `localhost`** | Yes | Yes |
| **Hosts that the worker may reach** | Yes | Yes |
| **The hub, and the ports of the runner** | No | No |
| **Programs of other workers** | No | No |
| **The cloud's metadata addresses, and the user's network** | No | No |
| **The user's files, and other processes** | No | No |

**Where it works:** on Linux, if programs may make namespaces inside of others. Ubuntu 24.04 and later needs [a rule](../crates/sandbox/README.md#browsers) for that. It doesn't work in our containers or on a Mac yet. There, the user is told so and the agent has no browser. A browser is never started with less.

### The driver

Tried on 2026-12-30 with the same browser and pages, while the computer was busy:

| | agent-browser 0.45 | Playwright CLI 0.1 |
|---|---|---|
| **To install** | One program of 26 MB | 20 MB and Node |
| **Start and open a page** | 2.3 s | 3.2 s |
| **Click or type** | 24 to 108 ms | 400 to 1,050 ms |
| **A page with 120 rows as text** | 25.8 KB | 33.8 KB |
| **Answer to a click** | 9 bytes | 97 to 665 bytes |
| **Memory, without the browser** | 27 MB | 150 MB |
| **An element that can't be used yet** | Fails at once and says why | Waits |

**Chosen: agent-browser,** because it is faster, says less and needs no Node. Playwright CLI is more patient, so an agent with ours has to use `wait`. Which driver is used is data, so it can be replaced. Speaking to the browser ourselves wasn't needed.

## The user's browser

- **An extension connects it,** and the user picks the tabs. Other tabs can't be reached.
- **It talks only to the runner on the same computer.** The hub knows that it is connected and for which worker, and sees no content.
- **The user is asked** for each worker, always sees which tab is shared, and can stop it at once.
- **Not Chrome's own [auto-connect](https://developer.chrome.com/docs/devtools/agents/use-cases/auto-connect).** It gives an agent the whole profile, with every tab and cookie.

### Which extension

**Not decided. Nothing is built until the user chooses.** Tried on 2026-12-31: Playwright's extension 0.7.0, built from its source, in headless Chromium with a made-up profile that was signed in to two test sites.

| Question | Playwright's extension |
|---|---|
| **Can an agent reach more than the picked tabs?** | **Yes.** With only a shop's tab picked, it read the login cookies of the bank and the mail site, also those that pages can't read. It opened the bank in a new tab, signed in as the user, and read it. It also opened a file of the computer. An extension from the store can only do that if the user allows files. |
| **What does the user agree to?** | Its dialog says so: it "exposes the entire browser to the client, including any signed-in sessions, cookies" |
| **Several workers?** | Yes, each with its own connection and tabs. One can't use another's tabs directly. But it could open the extension's own page and disconnect the other worker there. |
| **What does the token skip?** | The dialog and picking tabs. There is one token for all clients, and it doesn't expire. A connected agent read it from the extension's page, and then connected again without the user. It is also readable in the profile's folder, and in the command line that opens the browser. |
| **How does the user see and stop it?** | A tab group with the client's name, a mark on the tab, Chrome's own bar while a program controls a tab, and a page with "Disconnect". A new token doesn't disconnect anybody. |
| **A port of its own?** | Yes, a new one on `127.0.0.1` for each connection, opened by the client. Other programs can reach it, but need a secret path. That path is in the command line of the browser that is started, which other programs can read. |
| **agent-browser?** | Not directly: it stopped at the first command. With a small bridge of ours that answers four commands about tabs, it could look, click, open, go back and take a picture. |

That the path and the token are in the command line comes from reading the source, the rest from the trial.

So Playwright's extension breaks our first rule, that other tabs can't be reached. A filter in our runner could refuse those commands. But the token and the extension's page would still let any program without limits go around the runner.

| | Playwright's extension | A small one of our own |
|---|---|---|
| **Other tabs and cookies** | Reachable. Only our filter would be in the way. | Refused in the extension: only a list of allowed commands, only in picked tabs, and none for cookies or new tabs |
| **Leaving the site** | Allowed | The extension lets go of the tab and asks the user |
| **Token** | One for everything | None. The user says yes in the browser for each worker, until the worker ends |
| **Port** | One for each connection | None, with Chrome's [native messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging): Chrome starts our program, and only for our extension |
| **Permissions** | Control of tabs, all sites, tabs, groups, storage | Control of tabs, the tab that the user clicks, native messaging, storage. To be tried: whether it works without "all sites" |
| **To build** | The bridge and the filter in the runner | The same bridge, and the extension. Playwright's has about 2,100 lines with two pages and an old protocol. Ours needs less, but tests of its own |
| **To publish** | Nothing. The user installs it from the store | A developer account with a [one-time fee](https://developer.chrome.com/docs/webstore/register) and a privacy statement. [Review](https://developer.chrome.com/docs/webstore/review-process) takes a few days, or up to some weeks for strong permissions, and again for each update |
| **To maintain** | Follow their protocol, which is at version 3 | Follow Chrome |

**Recommended: a small one of our own,** because the promise "only this tab" has to be kept in the browser and not by what an agent is told. The runner and `hux browser` stay the same for the agent, with agent-browser behind the bridge. Playwright's code may be reused under its licence, Apache 2.0.

What stays true with any extension:

- **In a picked tab, the agent is the user.** It can do on that site whatever the user can. So a yes is for one site and one worker, and pages that move money or change passwords are better not picked.
- **It is no protection against an agent without limits.** Such an agent can read the profile's folder itself. The user's browser should only be offered to workers with limits, whose only way to it is the runner.
- **Chrome's bar shows in every window** while an agent has a tab, and [its Cancel stops all of them](https://developer.chrome.com/docs/extensions/reference/api/debugger).

Not tried: Chrome with a window and its bar, a version from the store, other browsers, macOS and Windows.

**For the user to decide:** our own extension or Playwright's, whether we publish in the Chrome Web Store and under which account, and whether workers without limits may have it at all.

## What agents use

One tool, as `hux browser …`, also for harnesses that have their other tools over MCP. The same commands work for both browsers.

| Command | What it does |
|---|---|
| `open`, `back`, `reload` | Go to a page |
| `look` | The page as short text, with a number for everything that can be used |
| `click`, `type`, `press`, `choose` | Use one of those numbers. `upload` is not built yet |
| `tabs`, `tab`, `accept`, `dismiss` | Tabs and dialogs |
| `allow` | Lets pages reach one more port of `localhost`, for a worker without limits |
| `wait` | For a text, an address or the end of loading |
| `screenshot` | A picture for the agent, only when asked for |
| `show` | A picture that is saved as an artifact, for the user and as evidence for the task |
| `errors` | The console and failed requests since the last time |
| `size` | The size of a phone, tablet or desktop |

- **The runner carries them out.** They don't go through the hub, because there are many and they must be fast. Other tools go to the hub as before, so this is the first kind that a machine offers itself.
- **We don't write our own automation.** Behind the tool is a replaceable [driver](#the-driver).
- **It is off until the user turns it on,** for everything, per project or per worker, and costs no tokens while it is off.
- **Text is short.** A long page is cut, and says how to get the rest.

## Work in each part

| Part | Work |
|---|---|
| **Runner** | Most of it: browser, driver, tool, picture and input |
| **Hub** | Little: passing on the picture and input, who has control, the setting, and closing with the worker |
| **Desktop and phone app** | One panel that shows a live session and sends input. It is also what simulators need |
| **Extension** | Connect, pick tabs, stop |

## Order

1. Commands, screenshots and errors on the machine's browser.
2. The live picture and taking over, in the desktop and phone apps.
3. Screenshots as evidence for a task, saved as [artifacts](./005-artifacts.md).
4. The user's browser. Waits for a [decision](#which-extension).

For step 2, the server's part is built: [workbench](../crates/workbench/README.md#the-browser-of-the-agent) has the API, and the apps need the panel. The browser in Docker sandboxes is not: [sandbox](../crates/sandbox/README.md#browsers) says why.

For step 3, recordings are left out. The driver needs `ffmpeg` for them, which the user would have to install, and a recording would have to stop while the user has control. A few pictures show most of what a recording would.

## Tests

- In CI against a real Chromium and local pages: every command, a slow page, a dialog, a download, a new tab, a crash of the browser.
- Limits: a page can't reach a refused host, a file or the hub's API.
- Two workers never share a profile, and nothing runs on after the worker ends.
- A slow viewer doesn't slow the agent. The user and the agent never act at once.
- A page with instructions for the agent gets it no permission.
