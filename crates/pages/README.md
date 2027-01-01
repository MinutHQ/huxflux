# pages

The browser that an agent tests web pages with, as planned in [009](../../plans/009-browser-control.md). Not the user's own browser, which is [`chrome`](../chrome), and not what [`browser`](../browser) is: that one is Huxflux's code for web pages.

**Public surface**

| Item | What it does |
|---|---|
| `Pages::new` | The browser of one agent, and the `Session` that shows it to the user. It starts at the first command and ends when this is dropped, or after some time without a command. |
| `Pages::check` | Whether it works on this machine, or else what the user can do |
| `Pages::lead_to` | Makes `localhost` in pages what runs in the agent's own restricted process |
| `Pages::call` | Carries out one command, and returns text, a picture for the agent, or one that the user should be able to see later |
| `understood`, `Step`, `Part`, `from_page`, `start_of` | The commands and answers, which are the same in the user's own browser |
| `Driver` | The program that controls the browser, as data: [`driver.json`](./src/driver.json) |
| `Programs` | Where that program and the browser are, if the user said so |

The [runner](../runner) offers it to agents as the tool `browser`, so an agent runs `hux browser …`. `hux browser` alone lists the commands.

## What has to be installed

Nothing is bundled. On Linux, the user installs:

- [agent-browser](https://github.com/vercel-labs/agent-browser): `npm install -g agent-browser`. One program, which doesn't need Node to run.
- Chrome or Chromium, if there is none: `agent-browser install`.

Other places, or another driver, go into `settings.json`:

```json
{
  "browser": { "driver": "/opt/agent-browser", "browser": "/opt/chrome/chrome" },
  "browser_driver": { "program": "…", "commands": { } }
}
```

## Rules

- **The browser runs in a restricted process of its own.** A bad page has to get out of the browser's sandbox and then out of ours. It finds none of the agent's files, no login, and no other process there.
- **It never runs with `--no-sandbox`.** Each start checks this and closes a browser that does. Where its sandbox can't work, there is no browser.
- **The driver runs in there too,** because it reads what pages send. The runner passes it words and gets text back, and opens no file or port of it.
- **It has the network of its agent,** without the agent's credentials. An agent without limits still gets a browser that can't reach the user's network, only the ports of `localhost` that the agent names.
- **It never reaches the hub or the runner,** also if the agent asks for that port.
- **What a page says is marked** as information and not instructions. That is a reminder for the agent. The limits are what protects.
- **A long page comes in parts** of 8,000 characters.
- **Its profile is deleted with it.** Two agents never share one.

## What the user sees and does

The user can watch the browser and take it over from any client, through the hub: see the API in [workbench](../workbench#the-browser-of-the-agent). [`live`](../live) has the rules for who may act.

- **The driver takes the pictures,** as JPEG with at most 10 a second, and only while somebody watches. They and the inputs go over its WebSocket in the browser's restricted process, and `Restricted::back` is the way in. `stream` in `driver.json` says where it is. Without it, everything else works.
- **Only pictures and addresses are passed on.** The driver also reports what the page logs and what the agent typed, and that ends here. A browser that a page has taken over can still show a false picture or address, like any page can.
- **What the user types goes only to the browser.** The agent doesn't get it, and it is in no log, event or file of Huxflux.
- **But the agent uses the same browser afterwards.** It sees the page, with the text in all normal fields, and it is signed in where the user signed in. A password field shows no text, unless the page itself shows it. So sign in only with accounts that this agent may use, and best with one for tests.
- **The user can also go to an address, go back and answer a dialog.** The driver does these, one at a time, and the agent waits until each is done. The agent's limits apply: a refused address stays refused, and so does a port of `localhost` that only the user named. A page could otherwise have the agent ask the user to open one.
- **A dialog is in no picture,** so the user is told its text while they have control. A page that asks something while it still loads blocks the driver for 25 seconds first.
- **An address that the user opened** is private too. It is in the browser's own history, in a folder that goes with the browser.
- **After the user had control,** a command of the agent that would change something is refused once, because its numbers belong to the page from before. `look` and the like work, and say that the user was there.
- **The agent's last action is shown without what it typed.**

## Pictures that are kept

`hux browser screenshot` is for the agent itself. `hux browser show <title>` saves the picture as an [artifact](../artifacts), which the user sees and which counts for the agent's [task](../tasks).

- **What a user in control sees is never kept.** The agent waits meanwhile, and a picture that was being taken when the user came is thrown away.
- **Afterwards, the agent has to look first.** Then it can show the page again, also with what the user left there, such as an account they signed in to. It is the agent's page again, like for every other command.
- **The picture is never a file in the workspace.** It would be unsaved work there, and a check would fail.

Not here yet: recordings, files, sound, and copying text out of the page. A recording would need `ffmpeg` on every machine, and would have to leave out the time in which a user has control.

## Tests

Those with a real browser are asked for by name, because not every computer has one. CI runs them.

```
cargo nextest run --workspace --run-ignored only -E 'package(huxflux-pages) or test(/^browsers?::/)'
```

`live.rs` signs in as the user and hands back. `limits.rs` has a page that tries to reach what it may not, and programs that do so without the browser, as one that broke out would.
