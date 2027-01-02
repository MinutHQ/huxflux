# viewer

Shows a preview of the hub on the device of an app, wherever that is. It is the app's side of [previews](../previews/README.md) with the reach `device`, as part of the [SDK](../sdk/README.md). It also lets `localhost` on that device lead to [the ports of a workspace](../previews/README.md#use-as-localhost).

| Item | What it does |
|---|---|
| `Hub` | One encrypted connection to the hub for everything, made again when it is lost. `ask` and `send` are for the whole API |
| `Hub::show` | Opens a server from `GET /v1/processes`. Returns a `Shown`, and a link that lets one browser in |
| `Shown` | `link` for one more browser, `close` to end it. Dropping it ends it on this device |
| `LocalName` | How the browser calls this device |
| `localhost` | Uses the chosen ports of a workspace, or all of them, at the same numbers here. Returns a `Localhost`. Dropping it ends it |
| `Localhost` | `state` and `next` say what is open and what is forwarded. `choose` and `put` change it |
| `Way` | How `localhost` reaches the hub. `Hub` is one, and the SDK has one for the hub at home |

To try it with a hub that uses a relay:

```sh
huxflux remote   # shows a pairing link
cargo run -p huxflux-viewer --example view -- 'huxflux://pair?…'        # lists the servers
cargo run -p huxflux-viewer --example view -- 'huxflux://pair?…' 5173   # opens one
cargo run -p huxflux-viewer --example view -- 'huxflux://pair?…' localhost wsp_…   # all ports of a workspace, or add some
```

## How it works

1. `show` listens at a free port of `127.0.0.1` and `::1`, and tells the hub which one.
2. Each connection of the browser becomes one request over HTTP/2, with a body in both directions. Nothing here looks into it, so WebSockets, live updates and big files need nothing special.
3. The hub treats it like a connection to a port of its own. It checks the address, the link, the cookie and where a request comes from.

- **Another program or website on the device** can connect to the port, but gets only a refusal without the cookie. Another name that leads to the port is refused.
- **A slow page holds up nothing else.** Each connection can have 256 KB on the way, and there is room for 128 of these. What the browser doesn't take stays with the server. One preview has at most 100 connections at once on a device.
- **After a lost connection** the page says that the hub can't be reached and tries again every two seconds. The port, the link and the cookie stay the same. The hub counts as lost after 25 seconds without a sign of life. After a restart of the hub, the preview is closed: open it again.
- **A port is never used twice** while the app runs, because a page of the last preview could still be open there.

## The same ports as in the workspace

- **Only ports where something listens now** open here, at `127.0.0.1` and `::1`, so other devices can't reach them. A port is given back when the server stops. At most 32 ports of a workspace open.
- **Each port says how it is:**

| `PortState` | Meaning |
|---|---|
| `Forwarded` | `localhost` leads there, at the port `at` |
| `AlreadyHere` | The workspace is on this computer and everyone here reaches the port. Nothing is done |
| `Taken` | Another program has the port. It keeps it. `free` is one that the user could take instead |
| `NotAllowed` | The system doesn't give it to this app, which is usual below 1024. `free` is above 8000, such as 8080 for 80 |
| `NotChosen` | The user chose others |
| `Waiting` | Chosen, but nothing listens there |
| `TooMany` | There are 32 already |

- **A taken port isn't tried again by itself** while the server runs, or this could take it from a program that only restarts. `put(port, port)` tries again, and `put(port, free)` uses another one. An app with fixed addresses doesn't find it there.
- **After a lost connection** the ports stay, and connections are reset until the hub is back. After a minute away, they are given back. That is also the end for an app whose access was removed. Nothing of ours is ever shown in place of the app.
- **Nothing is checked on the way in.** What that means, and what to tell the user before, is in [previews](../previews/README.md#use-as-localhost).

## For the apps

- Keep the `Hub` for as long as the app runs, and use it for chats and events too.
- Show the page in a web view that shares nothing with the app, or in the system's browser. If it doesn't know names under `.localhost`, use `LocalName::Ip` and a web view with a storage of its own for each preview, because all previews have the same address then.
- A phone stops apps in the background, and with them the port. Show the preview inside the app there. `localhost` works there only while the app is open, and only for the web view or browser that is next to it.
- On iOS and Android, the web view has to be allowed to load `http:` from this device only.

The ports are tested on a Mac in CI. Not tried yet on Windows, a phone or in Safari.
