# Apps and the hub SDK

The apps are native and are built on the redesign branch. The server and the SDK are built here, at the same time. The [SDK](../crates/sdk/README.md) is built in Rust. [Its Kotlin version](../crates/bindings/README.md) works on Linux with Java, and its Swift version on a Mac. Neither has run on a phone yet.

## Decided

- **Four native apps:** Mac, Linux, iOS and Android. No Tauri, no React and no shared interface code. Windows is left out for now, and so is Huxflux in a normal browser.
- **Performance, reliability and no crashes come first,** before reusing code.

- **The apps share only the SDK.** App logic isn't shared: each app writes its own, in the way that suits its platform. Sharing more was considered and turned down, because it made today's apps harder to change and prone to errors.

## What goes where

| Where | What |
|---|---|
| **Hub** | Everything that must be the same in all apps: a worker's status, what needs the user, what is unread, which actions are possible |
| **SDK** | Getting that to the app safely: pairing, encryption, live updates, the local copy, commands, uploads |
| **App** | Everything else: grouping and drawing a chat, lists, search on screen, drafts, navigation, shortcuts |

- **The SDK knows nothing about screens.** It returns what the API describes, and has no types made for one view.
- **If two apps need the same rule,** it belongs in the hub, or it is written in each app. It isn't a reason to grow the SDK.
- **It passes on the JSON of the API.** Each app makes its types from openapi.json. So the SDK stays small, never needs a change when the API grows, and can't disagree with it.
- **An app can do without a part of it.** The plain API stays complete.

## How it is built

| App | Interface | Uses the SDK |
|---|---|---|
| Mac | Swift: SwiftUI, with AppKit for long chats and diffs | Through Swift |
| iOS | Swift: SwiftUI, with UIKit for the same parts | Through Swift |
| Android | Kotlin: Jetpack Compose | Through Kotlin |
| Linux | Rust: GTK 4 with libadwaita | Directly |

Artifacts and app preview are web pages, so each app shows them in the system's web view, in a process of its own. Away from home, the SDK opens a port on the device for a preview. The [`viewer`](../crates/viewer/README.md) does that.

### Three layers

1. **The API** is the contract: HTTP and a live stream, described by [openapi.json](../crates/hub/openapi.json). Anyone can build a client without the SDK.
2. **The SDK** is one Rust library without any interface. [UniFFI](https://github.com/mozilla/uniffi-rs) makes the Swift and Kotlin versions.
3. **The apps** decide everything that the user sees.

The SDK is shared because these parts are where bugs hide, and they don't depend on the platform:

- pairing, keys, and the encrypted connection through the relay, which are Rust already
- the live stream: reconnecting, catching up, and noticing a gap
- a local copy, so that an app opens at once and can be read offline
- sending each command exactly once, also after a lost connection
- uploads and downloads that continue
- decrypting notifications on phones, in the small process that the system gives for it

### Rules for the SDK

- An error is a value. A panic never crosses into an app: it is caught, reported to the app, and the connection starts again.
- It never blocks the thread that calls it, and it draws nothing.
- An app gets what changed, not everything again. Updates are combined, so a fast agent can't flood the interface.
- An older app works with a newer hub, and says so when it is too old.
- Keys go to the system's keychain, through a small part that each app provides.

### Targets

The SDK's part is [measured](../crates/sdk/README.md#measured), and is far below. The apps are not built yet.

| | Target |
|---|---|
| Open the app and see your work | Under 0.5 s |
| Scrolling and typing with 50 active agents | No missed frames that a user would see |
| Memory on a computer, without web pages | Under 200 MB |
| From the network to the screen | Under 50 ms |

CI measures what it can, and fails when it gets worse.

### Tests

- Broken and cut-off messages, a hub that is killed, a network that comes and goes, and a clock that jumps.
- A day of heavy use without growing memory.
- One description of each feature with the same checks for all four apps, so that none falls behind unnoticed.

## Order

1. Done: the SDK with a small command line program that follows a chat.
2. Done: the Swift and Kotlin versions, tested in CI, where GitHub's Macs build the one for the iOS simulator too. Still to do: Android, and a person with a real device.
3. Done: [example data and an example hub](../crates/example/README.md) with scripted agents, so that every screen can be designed without real ones. The server itself has no demo mode.
4. Done: a [guide for app builders](../crates/hub/GUIDE.md), whose commands CI runs. Still to do: a list of API changes that apps have to follow, from the first release on.

## Open

- How the redesign branch gets the SDK: as a package with versions, or from the same repository.
- Which part draws terminals in each app.
