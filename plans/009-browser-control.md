# Browser control

Agents open pages, click, type and look, so that they can test what they build. Agreed on 2026-12-30, not built yet.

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
- **It uses a Chromium or Chrome that is installed.** Nothing is bundled. If there is none, "Set up" installs one after a click. Sandbox images have one.
- **It has the limits of its worker:** the same folders and hosts. This must be tested, because Chromium has a sandbox of its own that may not start inside ours.
- **A page is not trusted.** What it says is information for the agent, never permission.

**Clients show it as a [live session](./005-artifacts.md#live-sessions):** a moving picture, the address, and the last action of the agent. The user can take over, and the agent waits until they hand back. A phone, a desktop app and a cloud agent need nothing different. The picture is sent only while someone watches.

The desktop app doesn't use its own web view for this. On macOS that is Apple's engine, which agents can't control in the usual way, and it isn't on the machine of the agent.

## The user's browser

- **An extension connects it,** and the user picks the tabs. Other tabs can't be reached.
- **It talks only to the runner on the same computer.** The hub knows that it is connected and for which worker, and sees no content.
- **The user is asked** for each worker, always sees which tab is shared, and can stop it at once.
- **Use an existing extension first.** Playwright has [one](https://playwright.dev/mcp/configuration/browser-extension) where the user picks the tab. It seems to allow only [one connection per profile](https://github.com/microsoft/playwright/issues/42015), and may let an agent reach more than the tab. Check both before choosing it over a small one of our own.
- **Not Chrome's own [auto-connect](https://developer.chrome.com/docs/devtools/agents/use-cases/auto-connect).** It gives an agent the whole profile, with every tab and cookie.

## What agents use

One tool, as `hux browser …` or over MCP like every other tool. The same commands work for both browsers.

| Command | What it does |
|---|---|
| `open`, `back`, `reload` | Go to a page |
| `look` | The page as short text, with a number for everything that can be used |
| `click`, `type`, `press`, `choose`, `upload` | Use one of those numbers |
| `wait` | For a text, an address or the end of loading |
| `screenshot` | A picture, only when asked for. Can be saved as an artifact |
| `errors` | The console and failed requests since the last time |
| `size` | The size of a phone, tablet or desktop |

- **The runner carries them out.** They don't go through the hub, because there are many and they must be fast. Other tools go to the hub as before, so this is the first kind that a machine offers itself.
- **We don't write our own automation.** Behind the tool is a replaceable driver, such as [Playwright CLI](https://playwright.dev/agent-cli/introduction) or agent-browser. A trial decides: tokens, speed, reliability, and working inside our limits.
- **It is off until the user turns it on,** for everything or per project, and costs no tokens while it is off.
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
3. Screenshots and recordings as evidence for a task. Needs [artifacts](./005-artifacts.md).
4. The user's browser.

Step 1 starts when the restricted process works, because the browser runs inside it.

## Tests

- In CI against a real Chromium and local pages: every command, a slow page, a dialog, a download, a new tab, a crash of the browser.
- Limits: a page can't reach a refused host, a file or the hub's API.
- Two workers never share a profile, and nothing runs on after the worker ends.
- A slow viewer doesn't slow the agent. The user and the agent never act at once.
- A page with instructions for the agent gets it no permission.
