# Browser control

Agents open pages, click, type and look, so that they can test what they build. Agreed on 2026-12-30. Steps 1, 3 and 4 are built, on Linux, and the server's part of step 2.

## Two browsers

| | The machine's browser | The user's browser |
|---|---|---|
| **Where** | On the machine or in the sandbox where the agent runs | The Chrome that the user has open |
| **When** | Always the default | Only if the agent runs on the same computer as that Chrome |
| **For** | Testing, also on `localhost` | Pages where the user is signed in |
| **Signed in** | No. Each worker has its own empty profile | As the user |
| **Which tabs** | Its own | Only the one that it opened. Never the user's other tabs |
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

**Where it works:** on Linux, if programs may make namespaces inside of others. Ubuntu 24.04 and later needs [a rule](../crates/sandbox/README.md#browsers) for that. It doesn't work in our containers. On a Mac it can't, because macOS allows no sandbox inside of another. There, Chrome runs next to our limits, with only its own sandbox and our proxy as its way out. [How, and what is weaker](../crates/pages/README.md#on-a-mac). A browser is never started without its own sandbox.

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

Built on 2027-01-01 in [`chrome`](../crates/chrome/README.md), for Linux and Mac, and tested on Linux with a real Chromium. **Decided by the user:** our own small extension, which opens its own new tabs and manages only those. It never sees, lists, reads or changes the user's other tabs, and nobody picks one of them for an agent.

- **The user chooses it for one worker,** never for a project or as the default. Only then does that worker have it, in place of the machine's browser.
- **Only for a worker with limited access on the same computer.** The runner there has the only way to the extension. In a sandbox, on another machine or with full access, it is refused by the hub and again by the runner.
- **Each worker gets one tab** in a window of its own. Workers never share one.
- **The commands stay the same,** and so does what the agent is told: one line that there is a browser.

### What an agent can do there

**On an allowed site, the agent is the user.** It can read and do whatever the user can: send, buy, change settings, delete. A page doesn't know the difference, and neither does the extension. So:

- **The user allows each site, for each worker.** The first `open` of a site asks in "Needs you" and says that the agent acts in the user's name there. It is the permission `use_site` of the [usual rules](../crates/policy/README.md). It can be set to ask or never, and never to more.
- **A site is a whole address,** such as `https://mail.example.com`. Others with the same ending are asked for on their own. So is a page where a site sends the user to sign in.
- **It counts for this worker on this computer** until the user takes it back. That works at once, also in the middle of a turn: the hub is asked before each command. Without the hub, nothing happens.
- **Nothing in the user's network:** `localhost`, private addresses and names without a dot are refused. To test what it builds, a worker needs the machine's browser.
- **What a page says is never permission.** The agent is told to send, buy, change or delete only what the user asked for. That is advice for the agent, not a limit.

### Tabs, files and other pages

| What happens | What we do |
|---|---|
| **A link, a form, a script or a redirect leads to a site that isn't allowed** | The request is stopped before it leaves. The agent hears which site it was and can ask for it |
| **A link opens a new tab** | Opens in the worker's own tab where possible |
| **A page opens a window by itself** | The extension doesn't touch it. It belongs to the user, who can close it. The agent hears of it and can't use it |
| **Pages of other sites inside the page** | They load, as they always do. The agent can't read or click them, but a screenshot shows them |
| **A download that a server offers** | Stopped. A link with `download` or a file that a script makes still lands in the user's download folder, because Chrome can only change that for the whole browser |
| **Choosing a file** | Nothing opens, and the agent can't upload |
| **Dialogs** | The agent answers them, as in its own browser |
| **`chrome://`, the extension store, `file:`, other extensions** | Never opened, and Chrome itself keeps extensions out. If the user goes there after taking over, the worker loses the tab |
| **A page that never answers** | Its tab is closed |
| **Private windows** | The extension doesn't run there |

### Who is in control

- **The user always sees it:** the worker has its own window, Chrome shows its bar that an extension controls the browser, and the extension's button lists each worker by name.
- **Stop** ends it at once, also in the middle of a command. The tab stays open for the user, and the worker gets none until the user allows it again there. Cancel in Chrome's bar does the same for all workers.
- **Take over** pauses the worker. After handing back, the worker has to look at the page before it can use it. It is never told what the user typed.
- **When something ends:** if the agent, the runner or the connection ends, the worker's tab closes, except one that the user took over or stopped. If Chrome or the extension starts again, tabs that were left close too. If the hub is away, each command is refused.

### How they trust each other

Chrome's [native messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging): Chrome starts our program `hux` and talks with it directly. There is no port.

1. **The user connects once.** The app shows a code that works once and for 10 minutes, and the user types it into the extension. The code comes from the hub's API, which only the user can use.
2. **Each side proves that it knows the code,** without sending it. Then the runner gives the extension a new key of 256 bits. Every later connection begins with the same proof, in both directions.
3. **Disconnect** in the app forgets the key. A new connection needs a new code.

| Who tries | What stops them |
|---|---|
| **A website** | The extension takes no messages from pages, and shows none of its own to them |
| **Another extension** | Chrome starts our program only for our extension, and ours takes no messages from others |
| **A program that talks to the runner** | It doesn't know the key. Five wrong codes end a code |
| **A program that stands in for the runner** | It can't prove that it knows the key, so the extension does nothing for it |
| **An agent with limits** | It can't reach the folder with the key and the socket, or Chrome's folder |

**What this can't stop: any other program of the same user without limits.** It can read the key, and also Chrome's own folder with all cookies. That is true without us too. It is why workers with full access don't get this.

### The extension's permissions

| Permission | Why |
|---|---|
| `debugger` | The only way to click, type and look as a user does, and to stop requests before they leave |
| `nativeMessaging` | To talk with the runner without a port |
| `storage` | For the key, and for the numbers of its own tabs, so that they can be closed after a crash |

It has no access to sites, tabs, cookies, downloads or history by itself.

**But `debugger` is for every tab, and Chrome can't limit it to our own.** Chrome says so when the extension is installed: it can "read and change all your data on all websites". So that it uses only its own tabs is a rule in our code and not one of Chrome's. The code is written so that it can be checked: a tab's number never comes from outside, only from the tab that was just opened, in one place. Commands are a fixed list, and none takes a raw command for Chrome. If the extension itself had such an error, every tab would be open to it.

### Our own, and not another

- **Not Chrome's own [auto-connect](https://developer.chrome.com/docs/devtools/agents/use-cases/auto-connect).** It gives an agent the whole profile, with every tab and cookie.
- **Not Playwright's extension.** Tried on 2026-12-31 with version 0.7.0: with only a shop's tab picked, it read the login cookies of a bank and a mail site, and opened the bank signed in as the user. One token opens everything and doesn't expire.
- **It lies in [`crates/chrome/extension`](../crates/chrome/extension),** next to the code it talks with. Both ends of that protocol are ours and change together, and the runner brings the extension that fits it. It is plain JavaScript without a build step or dependencies, so what is reviewed is what runs.

### What is missing

- **Installing it is still by hand:** "Load unpacked" in Chrome's settings, from a folder that the runner fills. This needs Chrome's developer mode. A version in the Chrome Web Store needs a developer account and a review of some days or weeks, and the user decides about that.
- **The hub shows no live picture of it,** and the user can't take over from a phone. They see it in their own window.
- **One Chrome at a time.** The newest one that connects counts.
- Not tried: Chrome itself, a Mac, and Chrome from Snap or Flatpak, which can't start our program. Windows isn't built.

## What agents use

One tool, as `hux browser …`, also for harnesses that have their other tools over MCP. The same commands work for both browsers.

| Command | What it does |
|---|---|
| `open`, `back`, `reload` | Go to a page |
| `look` | The page as short text, with a number for everything that can be used |
| `click`, `type`, `press`, `choose` | Use one of those numbers. `upload` is not built yet |
| `tabs`, `tab`, `accept`, `dismiss` | Tabs and dialogs. The user's browser has no `tabs` and `tab` |
| `allow` | Lets pages reach one more port of `localhost`, for a worker without limits. Not in the user's browser |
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
| **Extension** | Connect, its own tabs, take over, stop |

## Order

1. Commands, screenshots and errors on the machine's browser.
2. The live picture and taking over, in the desktop and phone apps.
3. Screenshots as evidence for a task, saved as [artifacts](./005-artifacts.md).
4. The [user's browser](#the-users-browser).

For step 2, the server's part is built: [workbench](../crates/workbench/README.md#the-browser-of-the-agent) has the API, and the apps need the panel. The browser in Docker sandboxes is not: [sandbox](../crates/sandbox/README.md#browsers) says why.

For step 3, recordings are left out. The driver needs `ffmpeg` for them, which the user would have to install, and a recording would have to stop while the user has control. A few pictures show most of what a recording would.

## Tests

- In CI against a real Chromium and local pages: every command, a slow page, a dialog, a download, a new tab, a crash of the browser.
- Limits: a page can't reach a refused host, a file or the hub's API.
- Two workers never share a profile, and nothing runs on after the worker ends.
- A slow viewer doesn't slow the agent. The user and the agent never act at once.
- A page with instructions for the agent gets it no permission.
- The user's browser, with the real extension: hostile pages, other tabs, other programs and extensions, taking over, and every way that one side can end.
