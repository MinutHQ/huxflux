# chrome

Lets an agent use a tab of its own in the user's Chrome, where they are signed in. [009](../../plans/009-browser-control.md#the-users-browser) has the rules, their reasons and what they can't stop. The agent's own browser for tests is [`pages`](../pages).

Two halves: the crate runs in the [runner](../runner), and the extension in [`extension/`](./extension) runs in Chrome. Chrome starts [`hux`](../hux) between them.

**Public surface**

| Item | What it does |
|---|---|
| `Chrome::new`, `start` | The user's Chrome on this computer. After `start`, it can connect if the user allowed it before. |
| `Chrome::connect` | A code for the extension, and where the extension is. Tells Chrome about our program. |
| `Chrome::state`, `forget` | Whether it is connected, and the end of it |
| `Chrome::changes` | Tells when that may have changed, so that nobody has to keep asking |
| `Tab` | What one agent does there. Its tab closes when this is dropped. |
| `Tab::new_site` | The site that a command needs permission for |
| `Permit` | What the [hub](../sites) allows, which each command needs |

## Files

In the runner's folder, in `chrome`, for this user only: `extension/` for "Load unpacked", `key`, `socket`, and `host`, which Chrome starts. Chrome finds that by a small file that `connect` puts in the folders of Chrome and Chromium, and `forget` removes.

## The extension

Plain JavaScript without a build step.

| File | What is in it |
|---|---|
| `background.js` | The connection, the proof, and what the window may ask |
| `workers.js` | Which worker has which tab, stop and take over |
| `page.js` | One tab, and every command for it. **All rules about tabs and sites are here.** |
| `look.js`, `keys.js` | The page as text, and the keys that an agent may press |
| `popup.html`, `popup.js` | The window behind its button |

Its ID comes from `key` in `manifest.json`, which is a public key. Nobody has the private one: it was thrown away, because only the store would need one.

**To change it:** a new command goes into the `actions` of `page.js`, never as a raw command for Chrome. Don't add a permission without its reason in 009. `Page.setDownloadBehavior` and other commands for the whole browser must never be used, because they would change the user's own tabs.

## Connection

One JSON message per line between runner and `hux`, and Chrome's own format between `hux` and the extension. Chrome takes at most 1 MB in one message, and a longer command is refused.

`hello` from both sides has a random number. The proof is HMAC-SHA256 of both numbers and the side's own role, with the code or the key. So a proof can't be used again, or sent back to its sender. After it: `do` and `done` for a command, and `end` when an agent's program has ended.

## Tests

`cargo nextest run -p huxflux-chrome --run-ignored all`. Most run a real Chromium with the extension in it, so they have to be asked for. They look for `/usr/bin/chromium` and `/opt/pw-browsers/chromium`. Chrome itself can't be used for this, because it no longer loads an extension from the command line.

- `hostile.rs`: pages that try to lead the agent elsewhere or fool it
- `strangers.rs`: other programs at both ends
- `tabs.rs`, `user.rs`, `connecting.rs`: the user's own tabs, stop and take over, and what happens when something ends

`crates/cli/tests/chrome.rs` has the whole way with the real hub and runner.

**For a review by a security expert:** `page.js` first, where a request is allowed or stopped and where frames are told apart. Then the proof in `chrome_greeting.rs` and `background.js`, and `use_site` in [sites](../sites).
