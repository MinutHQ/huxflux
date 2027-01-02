# sdk

What every app needs to talk to a hub: the Mac, iOS and Android apps [through Swift and Kotlin](../bindings/README.md), the Linux app directly. It has no screens and no types made for one. The [API](../hub/GUIDE.md) is complete without it.

| Item | What it does |
|---|---|
| `Sdk::open` | The hubs that this device is paired with. Connects to all of them |
| `pair`, `pair_at_home`, `add_with_token` | Adds a hub: with the link of a QR code, with a code that the user types, or with the token of an app on the same computer |
| `Hub::state`, `next_state` | Whether it is connected, and what the user has to do if not: pair, sign in or update |
| `Hub::follow`, `follow_in_background` | The answer to a request, kept up to date. `load_older` gets more of a chat |
| `Hub::get` | The answer to a request, once. Also the text of `/v1/diagnostics`, for a file that the user can save |
| `Hub::send`, `outcome`, `commands`, `forget` | Changes something, once |
| `Hub::send_unsaved` | The same for something secret, now or not at all. See [below](#secrets) |
| `Hub::upload`, `download` | Files that go on after a lost connection |
| `Hub::show` | Keeps the changed files of some workspaces up to date |
| `Hub::looking_at` | The chats in front of the user now. No device is notified about them, so call it with nothing while the window is in the background or nobody uses the device |
| `Hub::register_phone`, `open_notification` | Notifications on a phone |
| `Hub::preview` | A server of an agent on this device, through the [viewer](../viewer/README.md) |
| `Hub::page_data` | What the page of an artifact saves, and whether the user lets it. See the [guide](../hub/GUIDE.md#pages-that-save-something) |
| `Hub::localhost` | [Ports of a workspace at `localhost`](../viewer/README.md#the-same-ports-as-in-the-workspace) of this device, at home or through the relay |
| `Hub::edit`, `unsent_edits`, `forget_edit` | Connects the editor of an artifact, and keeps what it couldn't send. See [below](#editing-artifacts) |
| `Sdk::sign_in` | For a relay that asks who the user is |
| `Sdk::is_this_computer` | Whether a machine is the computer that the app runs on. For "This Mac", or to open a folder in an editor |
| `Sdk::network_changed`, `set_active` | What only the system can tell the app. Call both |
| `Sdk::end` | Saves everything and frees the folder, even if the app still has a `Hub` |
| `Keys` | The app's part: one secret in the system's keychain |

To try it with the [example hub](../example/README.md), which prints a link:

```sh
cargo run -p huxflux-example -- --away
cargo run -p huxflux-sdk --example follow -- 'huxflux://pair?…' slow
```

## Data

**The SDK passes on the JSON of the API and knows only its frame:** `seq`, `data`, the `id` of an item, and how the events of a chat change it. So it needs no change when the API grows, and can't disagree with it. Each app makes its types from [openapi.json](../hub/openapi.json) in its own language, where they feel at home.

`follow` gives updates:

| Update | What to do |
|---|---|
| `Whole` | Replace what you have |
| `Changed` | `ids` is the new order, `items` are new or changed items, `texts` go to the end of `content.text`. In this order |
| `Refused` | The hub said no, such as for something that is gone. What you have stays |

- **`is_fresh` is false** for the local copy, and from the moment the connection is lost or the app is put away. An update with nothing else in it says so. It is true again once everything that was missed has arrived.
- **`seq`** is the last event in the data. When the user sees the end of a chat, send it to `/v1/agents/{id}/read`. The number of the last entry isn't enough, because the end of a turn is an event without an entry.

Only the transcript of a chat is kept up to date from events alone. Everything else is asked for again after an event with one of its `topics`, 100 ms later, so that many events cause one request. A topic is `machine`, `machine:mch_…` or the event itself, such as `machine.connected`. Name the events if only some matter: each message to an agent is a `machine.command_queued` too. To know which machines can be reached, name `machine.connected`, `machine.disconnected` and `machine.removed`: a removed one doesn't disconnect first.

**Without a window,** after `set_active(false)`, only what `follow_in_background` began goes on, and the hub sends only the events for that. Use it for the little that the user should hear of then, such as `/v1/needs-you` with the topic `needs-you`. With events instead of topics, the hub sends all but the words of agents. On a phone the system stops the app soon, so use notifications there.

## Editing artifacts

The app shows [artifact-editor](../../packages/artifact-editor/README.md) in a web view. `Hub::edit` connects it with the hub, at home or through the relay:

1. Give `hear` every message of the editor. It takes what is for the hub, and ignores the rest.
2. Ask `next` again and again, and give the editor what comes, as it is.
3. Keep the `Editing` as long as the editor is open. Dropping it makes the user leave the document.

**What the user writes isn't lost.** When something waits for longer than half a second, the SDK saves it encrypted on this device. It is sent as soon as the hub can be reached, without the editor too, and after a restart of the app. `unsent_edits` lists what still waits. An edit with a `problem` can't be sent any more, such as when the artifact was deleted. Show its `words` to the user, then call `forget_edit`. Without that, it is forgotten after 30 days.

## Secrets

`send` saves a command on the device, encrypted, until the hub has answered. That is wrong for a password or key that the user gives, so send those with `send_unsaved`:

- **Nothing of it is saved,** and it isn't in `commands`. Without a connection it fails at once, such as with `hub_unavailable`, and isn't sent later. So after every problem but `outcome_unknown`, the hub doesn't have it, and the user can give it again.
- **It returns the hub's answer.** If that is lost, the same is sent again with the same key, for a minute at most. After `outcome_unknown`, ask for `/v1/secret-requests` to see whether the agent still waits.

## What it promises

- **Nothing is missing.** It goes on from the last event after a lost connection. When it can't know what it missed, it loads everything again: after a `reset`, after a minute away, when something can't be read, or when the hub was set back.
- **A dead connection is noticed** after 30 seconds without a sign of life, or at once after `network_changed`. It tries again after half a second, then less often, up to 30 seconds.
- **Home first, then the relay.** An app that was paired at home learns where the relay is, and works elsewhere from then on.
- **A command is carried out once.** It is saved before it is sent, unless it is a [secret](#secrets), and sent with the same key until the hub answers, also after the app was killed. Commands with the same path stay in order. The hub remembers a key for a day, so after 22 hours without an answer the outcome is `outcome_unknown`, and it isn't sent again.
- **A fast agent can't flood the app.** There are at most 30 updates a second for each `follow`, and they wait until the app asks. A chat keeps at most 1,000 entries more than the app has loaded.
- **The local copy can be lost, never wrong.** Each file is encrypted with a key from the keychain, and checked when it is read. A damaged one is deleted and loaded again. It is kept when the app is updated, so it can lack a field that is new in the API. If your model can't read it, show nothing and wait for the fresh data. Copies older than 60 days, or beyond 200 MB, are deleted.
- **Without room on the disk** there is no copy, and a command could be lost if the app ends before it is sent. Everything else works.
- **It never blocks the calling thread.** It has two threads of its own. Only `open_notification` waits for the keychain.
- **A panic is an error with the code `internal`,** and the connection starts again.

## Rules for apps

- **One `Sdk` in each app.** A second one with the same folder gets `already_open`, such as when the user starts the app twice. Show the first one then. After a crash, the folder is free at once. To open it again in the same process, call `end` first: a screen that still has a `Hub`, a `Following` or an `Editing` keeps the folder in use. On iOS, the small process for notifications uses only `open_notification`, and needs access to the same keychain entry.
- **Ask for the next update from one place,** and apply updates in order.
- **Keep the `Following`** as long as the screen is there. Dropping it ends it.
- **After pairing with the same hub again,** use the new `Hub`. The old one does nothing more.
- **An address at home needs HTTPS,** unless it is this computer. Otherwise anyone in the same network could read the token. Use the link there, which is encrypted.

## Problems

`message` is for people. `code` is for the app, and mostly the hub's. These are the SDK's own:

| Code | Meaning |
|---|---|
| `hub_unavailable`, `hub_too_slow` | No answer. It can work later |
| `not_paired`, `sign_in_required`, `app_too_old` | As in the state |
| `outcome_unknown` | Nobody knows whether the hub carried out a command |
| `command_not_found` | It was forgotten, or its answer is no longer known |
| `keys_unavailable` | The saved secret can't be read |
| `already_open` | Another process uses the folder, or this one without `end` |
| `storage` | The disk is full or broken |
| `closed` | The hub or the app was closed |
| `not_protected`, `invalid_address`, `invalid_request`, `invalid_hash` | A mistake in what the user or the app gave |
| `not_followable`, `unclear_answer`, `too_large` | The answer is something else than expected |
| `document_began_again` | What was written offline belongs to a document that the hub no longer has |
| `unreadable` | A notification for another app |
| `no_web_push`, `push_unavailable`, `no_relay` | Something isn't set up |
| `localhost_off` | It has ended. Why is in the last state |
| `internal` | A mistake in the SDK. Please report it |

## Measured

On this project's Linux build machine, without optimization, with a hub on the same computer:

| | Target | Measured |
|---|---|---|
| Open the app and have a chat of 50 entries from the hub | 500 ms | 17 ms |
| The same from the local copy, without a hub | 500 ms | 12 ms |
| From the hub to the app, for a word of an agent | 50 ms | 0.5 ms, and 1 ms for the slowest of 100 |
| Memory of the example program | 200 MB for an app | 12 MB |

Tested on Linux and, in CI, on a Mac. Not tried yet on a phone, nor over a real relay on the internet.
