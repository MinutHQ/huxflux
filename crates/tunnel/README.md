# tunnel

An encrypted connection between an app and a hub, through something that neither has to trust. Both sides use it, so an app written in Rust gets everything it needs here.

| Item | What it does |
|---|---|
| `App` | Reaches a hub through a relay. `connect` returns a stream for one HTTP connection to the hub's API: HTTP/1.1, or HTTP/2 for many requests at once |
| `sign_in`, `Session` | Signing in to a relay that asks who the user is. A session renews itself and lists the user's hubs |
| `Link` | What the QR code contains |
| `WayToHub` | The same without a code, for a runner. Nothing in it is secret |
| `Identity`, `PublicKey` | The key of an app or a hub |
| `connect`, `accept` | The two sides of the encryption |
| `dial`, `bytes` | A WebSocket, and a WebSocket as a stream of bytes |

## How it works

TLS 1.3 from `rustls` runs inside a WebSocket. Both sides show a bare Ed25519 key instead of a certificate ([RFC 7250](https://www.rfc-editor.org/rfc/rfc7250)). The app accepts exactly the key from the QR code. The hub accepts any app, learns its key, and then decides what it may do.

- Only TLS 1.3, only Ed25519, and no session is ever resumed. So every connection proves again who is there.
- The key exchange is X25519 together with ML-KEM-768, so what is recorded today stays secret even from later quantum computers. An app without ML-KEM can use X25519 alone, and browsers do.
- Both sides must name the protocol `huxflux/1`.

**Why not Noise?** Its usual library for Rust says that it has had no formal audit. `rustls` has had one, and the hub uses it already.

**An app in another language** needs a TLS 1.3 library that supports raw public keys for both sides. Phones can use this crate through a native module.

**Web pages** use this crate as [WebAssembly](../browser/README.md), with the same protocol. There, `App`, `sign_in`, `dial` and `bytes` don't exist, because the page opens the WebSocket.
