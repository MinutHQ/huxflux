# pages

The browser that an agent tests web pages with, as planned in [009](../../plans/009-browser-control.md). Not the user's own browser, and not what [`browser`](../browser) is: that one is Huxflux's code for web pages.

**Public surface**

| Item | What it does |
|---|---|
| `Pages::new` | The browser of one agent. It starts at the first command and ends when this is dropped, or after some time without a command. |
| `Pages::check` | Whether it works on this machine, or else what the user can do |
| `Pages::lead_to` | Makes `localhost` in pages what runs in the agent's own restricted process |
| `Pages::call` | Carries out one command, and returns text or a picture |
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

## For the live picture

Step 2 in the plan adds a picture that clients can watch, and taking over. These are the places for it:

- The driver can send pictures and take input over a WebSocket in the browser's restricted process. `Restricted::back` is the way in, as it is for `localhost` of an agent.
- `Pages::open` is a lock that each command holds. Whoever takes over holds it too, so the user and the agent never act at once.
- `Driver` gets one more entry that says how to start that.

## Tests

Those with a real browser are asked for by name, because not every computer has one. CI runs them.

```
cargo nextest run --workspace --run-ignored only -E 'package(huxflux-pages) or test(/^browsers?::/)'
```

`limits.rs` has a page that tries to reach what it may not, and programs that do so without the browser, as one that broke out would.
