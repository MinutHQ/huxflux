# relay-client

Reaches a hub from a web page, through a relay that can read nothing. At home, use the hub's own address instead.

```ts
import { openHub, pair, savedHubs, takeLink } from "@huxflux/relay-client"

// First, before anything else can read the address. The link works once, for ten minutes.
const link = takeLink()
const [known] = await savedHubs()
const hub = link ? await pair(link, "Firefox on my laptop") : known ? await openHub(known.key) : null
if (!hub) throw new Error("Ask the user to paste a link, and pass it to pair().")

const answer = await hub.fetch("/v1/agents")
const { seq, data } = await answer.json()

const stop = new AbortController()
await hub.follow({
  after: seq,
  topics: ["agent"],
  signal: stop.signal,
  onEvent: (event) => show(event),
  onReset: async () => (await loadEverythingAgain()).seq,
  onConnected: (isConnected) => showStatus(isConnected),
})
```

| Item | What it does |
|---|---|
| `takeLink` | Returns the pairing link in the page's address and removes it from there |
| `pageLink` | The address that opens a page with a pairing link. `huxflux remote --page <address>` shows one with a QR code |
| `pair` | Pairs, and saves the access in this browser |
| `savedHubs`, `openHub` | The hubs that this browser knows. Nothing connects before the first request |
| `RemoteHub` | `fetch`, `follow`, `disconnect` and `forget` |
| `RemoteError`, `codeOf` | Errors with a code |

## What is different from the browser's own `fetch`

- **Only paths.** The token is added by itself. Redirects are not followed.
- **The content can be anything except a stream.** A `File` is read in parts while it is sent.
- **Images and downloads need their content first,** because an address in a page can't go through the relay: `URL.createObjectURL(await answer.blob())`.
- **At most six requests at once,** as in a browser. Others wait. `follow` has its own connection.
- **Read a long answer to its end or cancel it.** Until then it keeps its connection.
- **A relay with sign-in doesn't work yet,** because a page can't send its access token when it opens a WebSocket. Use one with `--hubs`.
- **WebSockets don't work through the relay.** Nothing for apps needs one today. A terminal will have to use events and requests, or the hub has to allow it first.

## Errors to react to

| Code | Meaning | What to do |
|---|---|---|
| `relay_unavailable` | The relay can't be reached, or the hub isn't connected to it. A page isn't told which | Try again. `follow` does by itself |
| `connection_lost` | It ended before the answer was complete | Repeat it. For a command, use the same `Idempotency-Key` |
| `not_secure` | Something other than the hub answered | Never go on |
| `not_paired` | The user removed this browser. It is in the answer of `fetch`, and `follow` throws it | `forget`, then ask for a new link |
| `invalid_link`, `invalid_code` | It isn't a link, or was used, or is too old | Ask for a new one |

## The page

- It needs HTTPS or `localhost`. The browser gives no keys to other pages.
- With a content policy, allow `script-src 'self' 'wasm-unsafe-eval'` and `connect-src` with the relay as `wss://…`.
- **Whoever serves the page can do everything that the user can,** see [what is protected](../../crates/remote/README.md#a-browser). Load no scripts from others.

**What is saved:** the token and this browser's private key, encrypted in IndexedDB with a key that the browser doesn't give out. So they aren't readable in exports of the storage. This does not stop a harmful script in the page, which can ask the browser to decrypt them, or someone who can use this browser profile. Safari deletes the storage of a page that wasn't used for seven days. Then the user pairs again.

## Build and test

```sh
pnpm --filter @huxflux/relay-client wasm           # after a change in crates/browser or crates/tunnel
pnpm --filter @huxflux/relay-client test
cargo build --locked -p huxflux-cli -p huxflux-relay --bins
pnpm --filter @huxflux/relay-client test:browser   # a real hub, relay and browser
```

`wasm` needs Rust, `clang` and [`wasm-bindgen`](https://github.com/wasm-bindgen/wasm-bindgen/releases) in the version of `Cargo.lock`. The same sources give the same bytes on every computer with the same `clang`. The `.wasm` file isn't in Git, so **a build of an app that uses this package has to run `wasm` first**. It is 373 KB with gzip and 290 KB with Brotli, and is downloaded when it is first used.
