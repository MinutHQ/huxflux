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
- **Use an existing extension first.** Playwright has [one](https://playwright.dev/mcp/configuration/browser-extension) where the user picks the tab. It seems to allow only [one connection per profile](https://github.com/microsoft/playwright/issues/42015), and may let an agent reach more than the tab. Check both before choosing it over a small one of our own.
- **Not Chrome's own [auto-connect](https://developer.chrome.com/docs/devtools/agents/use-cases/auto-connect).** It gives an agent the whole profile, with every tab and cookie.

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
4. The user's browser.

For step 2, the server's part is built: [workbench](../crates/workbench/README.md#the-browser-of-the-agent) has the API, and the apps need the panel. The browser in Docker sandboxes is not: [sandbox](../crates/sandbox/README.md#browsers) says why.

For step 3, recordings are left out. The driver needs `ffmpeg` for them, which the user would have to install, and a recording would have to stop while the user has control. A few pictures show most of what a recording would.

## Tests

- In CI against a real Chromium and local pages: every command, a slow page, a dialog, a download, a new tab, a crash of the browser.
- Limits: a page can't reach a refused host, a file or the hub's API.
- Two workers never share a profile, and nothing runs on after the worker ends.
- A slow viewer doesn't slow the agent. The user and the agent never act at once.
- A page with instructions for the agent gets it no permission.
