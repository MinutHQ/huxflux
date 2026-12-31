# viewer

Shows a preview of the hub on the device of an app, wherever that is. It is the app's side of [previews](../previews/README.md) with the reach `device`, for the later SDK for Mac, iOS, Android and Linux.

| Item | What it does |
|---|---|
| `Hub` | One encrypted connection to the hub for everything, made again when it is lost. `ask` and `send` are for the whole API |
| `Hub::show` | Opens a server from `GET /v1/processes`. Returns a `Shown`, and a link that lets one browser in |
| `Shown` | `link` for one more browser, `close` to end it. Dropping it ends it on this device |
| `LocalName` | How the browser calls this device |

To try it with a hub that uses a relay:

```sh
huxflux remote   # shows a pairing link
cargo run -p huxflux-viewer --example view -- 'huxflux://pair?…'        # lists the servers
cargo run -p huxflux-viewer --example view -- 'huxflux://pair?…' 5173   # opens one
```

## How it works

1. `show` listens at a free port of `127.0.0.1` and `::1`, and tells the hub which one.
2. Each connection of the browser becomes one request over HTTP/2, with a body in both directions. Nothing here looks into it, so WebSockets, live updates and big files need nothing special.
3. The hub treats it like a connection to a port of its own. It checks the address, the link, the cookie and where a request comes from.

- **Another program or website on the device** can connect to the port, but gets only a refusal without the cookie. Another name that leads to the port is refused.
- **A slow page holds up nothing else.** Each connection can have 256 KB on the way, and there is room for 128 of these. What the browser doesn't take stays with the server. One preview has at most 100 connections at once on a device.
- **After a lost connection** the page says that the hub can't be reached and tries again every two seconds. The port, the link and the cookie stay the same. The hub counts as lost after 25 seconds without a sign of life. After a restart of the hub, the preview is closed: open it again.
- **A port is never used twice** while the app runs, because a page of the last preview could still be open there.

## For the apps

- Keep the `Hub` for as long as the app runs, and use it for chats and events too.
- Show the page in a web view that shares nothing with the app, or in the system's browser. If it doesn't know names under `.localhost`, use `LocalName::Ip` and a web view with a storage of its own for each preview, because all previews have the same address then.
- A phone stops apps in the background, and with them the port. Show the preview inside the app there.
- On iOS and Android, the web view has to be allowed to load `http:` from this device only.

Not tried yet on a Mac, a phone or in Safari.
