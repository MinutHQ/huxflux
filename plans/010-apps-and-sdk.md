# Apps and the hub SDK

The apps are native and are built on the redesign branch. The server and the SDK are built here, at the same time. The SDK is not built yet.

## Decided

- **Four native apps:** Mac, Linux, iOS and Android. No Tauri, no React and no shared interface code. Windows is left out for now, and so is Huxflux in a normal browser.
- **Performance, reliability and no crashes come first,** before reusing code.

## Proposal

| App | Interface | Uses the SDK |
|---|---|---|
| Mac | Swift: SwiftUI, with AppKit for long chats and diffs | Through Swift |
| iOS | Swift: SwiftUI, with UIKit for the same parts | Through Swift |
| Android | Kotlin: Jetpack Compose | Through Kotlin |
| Linux | Rust: GTK 4 with libadwaita | Directly |

Artifacts and app preview are web pages, so each app shows them in the system's web view, in a process of its own.

### Three layers

1. **The API** is the contract: HTTP and a live stream, described by [openapi.json](../crates/hub/openapi.json). Anyone can build a client without the SDK.
2. **The SDK** is one Rust library without any interface. [UniFFI](https://github.com/mozilla/uniffi-rs) makes the Swift and Kotlin versions.
3. **The apps** decide everything that the user sees.

The SDK is shared because these parts are where bugs hide, and four versions would have four sets of them:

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

### Targets, not measured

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

1. The SDK with a small command line program that follows a chat.
2. The Swift and Kotlin versions, built in CI. Mac and iOS need GitHub's Mac machines, and a person with a real device.
3. A demo mode of the hub with made-up projects, workers and questions, so that every screen can be designed without real agents.
4. A guide for app builders, and a list of API changes that apps have to follow.

## Open

- How the redesign branch gets the SDK: as a package with versions, or from the same repository.
- Which part draws terminals in each app.
