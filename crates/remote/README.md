# remote

Makes the hub reachable from anywhere through a relay that can read nothing. Off until the user chooses a relay.

**Owns:** the chosen relay with the hub's token there, and the public keys of the apps that may connect from anywhere. Tables start with `remote`.

**Public surface**

| Item | What it does |
|---|---|
| `use_relay` | Chooses a relay, or none |
| `create_link` | A link for a QR code that adds one app |
| `pair_app`, `add_key` | Connects an app's key with its access |
| `client_of`, `relay` | Reads |
| `Remote` | The hub's key and whether it is connected |
| `serve` | Stays connected to the relay and serves the API to paired apps |
| `routes` | Everything under `/v1/remote` |

**Events:** `remote.relay_set` and `remote.changed`, about `remote`.

## How it works

1. The hub opens a connection to the relay and keeps it open. Nothing connects to the hub, so no port has to be open.
2. An app asks the relay for the hub. The hub opens a second connection for this app, and the relay joins the two.
3. App and hub set up [encryption](../tunnel/README.md) through it. Then the app sends the same HTTP requests as at home, with its token.

**Pairing:** the QR code has the relay's address, the hub's address there, the hub's public key and a pairing code. The code works once, for ten minutes. An app that was paired at home sends its key to `/v1/remote/key` instead.

**A short code to type works only at home.** Through a relay it isn't enough, because the relay could pretend to be the hub. Copy the whole link where there is no camera.

**After a lost connection** an app follows `/v1/events` from its last event, as at home.

## Threat model

**What is protected:** everything that apps and the hub say to each other, and who may use the hub. An app can start agents that run programs, so access to the hub is access to the machines.

| Someone who… | can | can't |
|---|---|---|
| runs or takes over the relay | see when a hub and how many apps are connected, their network addresses and how much they send. Stop or delay everything. Block pairing for a while with wrong codes | read or change anything, pretend to be the hub or an app, learn an app's key |
| listens on the network | see less than the relay, because HTTPS is around it | the same |
| knows only the hub's address | open connections and see the hub's public key. Use up its room for connections | reach anything but pairing |
| sees the QR code within ten minutes | add an app before the user does. The user then sees an unknown app in the list, and their own app fails | use it a second time |
| steals an app's token | nothing from elsewhere without a key that is paired as well. At home, use the hub as that app | |
| steals a phone | use the hub until the user removes the phone | |
| reads the hub's files | everything. They have the key, and the hub's own token for this computer | |

### A browser

The relay can read as little as with any other app. But a web page is loaded again each time, so **whoever serves the page must be trusted**: they could change its code, and then use the hub as the user.

- **The relay must never serve the page.** Otherwise it could read everything after all.
- **To trust nobody else,** host the page yourself. It is only files, so any web server with HTTPS will do, or `localhost`. Apps from a store or an installer don't have this problem.
- **The pairing link** is after `#` in the address, so it isn't sent to whoever serves the page. The page removes it at once. The browser's history can still have it, but it works only once.
- **The private key** is encrypted in the browser's storage. That doesn't stop a harmful script in the page or an extension that can read it: both can use the hub, and can copy the key and the token.
- **No protection from later quantum computers.** The cryptography for browsers has no ML-KEM yet.
- Any page can connect to a relay, but can't do more there than someone who knows only the hub's address.

**What ends access:** removing an app cuts its open connections at once, and its key and token stop working. Switching the relay off cuts off everyone.

**Not protected:** the push service of a phone's publisher sees when something is sent. Whoever publishes an app can read what that app shows.

## What a person should review

Nothing here has been reviewed by a security expert yet. Do that before the official relay is offered to users. Ours, and so most likely to be wrong:

1. `tunnel_secure.rs`: the two checks of keys and signatures that replace certificates, and the TLS settings.
2. `remote_connection.rs`: what an unknown app can reach, and how a removed one is cut off.
3. `pair_app` and `add_key`: when a key belongs to an app.
4. `relay_hubs.rs`: who gets which half of a connection, and the limits.
5. `browser_page.rs`, `browser_wire.rs` and `packages/relay-client`: whether a page can get past the checks of `tunnel`.
6. How the private key is stored: the file `remote-key` that only this user can read, without a password.
7. Abuse of an open relay: it passes on anything for anyone who runs a hub, or something that looks like one.

## What an app must do

- Make its own key once and keep it in the key store of the device. Never send the private key.
- Read the link, check that the hub has exactly the key in it, and pair on the first connection. Connect again afterwards.
- Use one connection for events and one or more for requests. Each is a new encrypted connection.
- Connect again with growing waits. `hub_offline` means that the hub's computer is off or has no network.
- After the answer `not_paired`, forget the token and ask the user to scan a new code.
- At home, prefer the hub's own address.

## Not here yet

Runners on other machines through the relay, more than one relay at a time, and an official relay. Nothing is deployed.
