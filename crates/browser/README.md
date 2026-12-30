# browser

Lets a web page reach a hub through a relay. It is the app's side of [tunnel](../tunnel/README.md), built as WebAssembly.

Pages don't use it directly. [`packages/relay-client`](../../packages/relay-client/README.md) builds it and has the part in TypeScript.

| Item | What it does |
|---|---|
| `Connection` | One encrypted connection. The page opens the WebSocket and passes bytes on |
| `newKey`, `readLink` | A private key, and what a pairing link contains |
| `Client`, `Answer`, `Wire` | The same without JavaScript, for tests |

- **TLS is `rustls` and HTTP is `hyper`,** as in the hub. Only the way in and out is ours.
- **The cryptography is `ring`,** because `aws-lc` can't be built for browsers. It has no ML-KEM, so the key exchange is X25519 alone. `rustls` calls its provider for `ring` deprecated for that reason.
- **ChaCha20-Poly1305 comes first.** In WebAssembly it is about twice as fast as AES.
- **A page can't make a WebSocket wait.** What arrives faster than it is read stays in memory, at most as much as one answer.
- There is no clock here. The TypeScript part ends what takes too long.
