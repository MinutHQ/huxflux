# remote

Makes the hub reachable from anywhere through a relay that can read nothing. Off until the user chooses a relay.

**Owns:** the chosen relay with the hub's token and sign-in there, and the public keys of the apps that may connect from anywhere. Also the hub's web address for agents outside, with its certificate. Tables start with `remote`.

**Public surface**

| Item | What it does |
|---|---|
| `use_relay` | Chooses a relay, or none |
| `sign_in` | Saves that the hub is signed in to its relay, or ends a sign-in that came too late |
| `create_link` | A link for a QR code that adds one app |
| `pair_app`, `add_key` | Connects an app's key with its access |
| `set_outside` | Turns the web address for agents outside on or off |
| `client_of`, `relay`, `signed_out`, `outside` | Reads |
| `Remote` | The hub's key and whether it is connected |
| `way_to_hub` | What the runner of one machine far away needs to find this hub |
| `LastWords` | What the relay may tell the user's devices when the hub is away |
| `Admitted` | Which machines may come through a relay with a sign-in |
| `serve` | Stays connected to the relay and serves the API to paired apps |
| `routes` | Everything under `/v1/remote` |

**Events:** `remote.relay_set`, `remote.changed`, `remote.outside_set` and `remote.outside_changed`, about `remote`.

## How it works

1. The hub opens a connection to the relay and keeps it open. Nothing connects to the hub, so no port has to be open.
2. An app asks the relay for the hub. The hub opens a second connection for this app, and the relay joins the two.
3. App and hub set up [encryption](../tunnel/README.md) through it. Then the app sends the same HTTP requests as at home, with its token.

**Pairing:** the QR code has the relay's address, the hub's address there, the hub's public key and a pairing code. The code works once, for ten minutes. An app that was paired at home sends its key to `/v1/remote/key` instead.

**Sign-in:** a [relay](../relay/README.md) can ask who the user is. `huxflux remote <address>` then shows an address to open in any browser, and apps do the same with `POST /v1/remote/sign-in`. The hub renews its sign-in by itself. When it ends, "Needs you" says so, and only access from elsewhere stops.

**A sign-in that the hub no longer needs ends at the relay too:** after another relay, none, or a new sign-in. The hub keeps it in `remote_ended` until the relay has confirmed. So it also ends if the hub stops or the relay can't be reached at that moment: the hub tries again every ten minutes and at each start. After 90 days it gives up, because the relay has forgotten it by then.

**Signing in never gives access to a hub.** Each device is paired once with the link or QR code. After that, the user picks the hub by its name. Otherwise, whoever runs the relay or the identity provider could pretend to be the user, or pretend to be the hub.

**A short code to type works only at home.** Through a relay it isn't enough, because the relay could pretend to be the hub. Copy the whole link where there is no camera.

**A runner on another machine** can come through the relay too, such as one in a [cloud sandbox](../sandboxes/README.md). `huxflux runner --hub "huxflux://hub?…" --code-file …` needs no key of its own: it knows the hub's key, and shows a code that works once and then its token. It reaches only what a runner needs, which `remote_machines.rs` lists.

**Through a relay with a sign-in,** the address of a sandbox's runner also has a pass. The hub makes it from its own token at the relay and the machine's ID, so nothing has to be saved, and names its hash to the relay for as long as the sandbox is wanted or runs. It opens the relay only. The hub still asks for the code and the token.

**After a lost connection** an app follows `/v1/events` from its last event, as at home.

## A web address for outside agents

Other agent systems [reach the hub](../connections/GUIDE.md) with ordinary clients for MCP and A2A, at an address such as `https://4f0c….hubs.example.com`. The hub still opens no port, and the encryption ends here, not at the relay.

`huxflux remote --outside on` turns it on and shows the address, or `POST /v1/remote/outside` with `{ "on": true }`. `outside` in `GET /v1/remote` says how it goes: `off`, `connecting`, `not_offered` by this relay, `preparing` the certificate, or `open`.

- **Only `/mcp`, `/a2a/…`, `/.well-known/agent-card.json` and what [signing in](../connections/README.md#signing-in) needs answer.** `/mcp` and `/a2a/…` need the key or a token of a connection, which is checked before the content is read. An app's token opens nothing, and nothing of `/v1` is there. A connection without a valid key ends after a minute.
- **The name is random and belongs to this hub.** The relay makes it from the hub's secret, so nobody else can get it, even after the hub is gone. Another relay gives another name, and the user has to turn it on again there. Turning it off and on keeps the name.
- **The address isn't secret,** because all certificates are listed publicly. The keys are what protects the hub.
- **The certificate** comes from Let's Encrypt, or from the issuer the user names. Turning it on accepts the issuer's terms. The hub makes the key and never sends it anywhere. The issuer checks the name with TLS-ALPN-01, for which it opens a connection through the relay to the hub.
- **Renewal** starts after two thirds of the certificate's life. A hub that was away renews when it is back, and shows nobody a certificate that has ended. After a failure it waits 15 minutes, then an hour, six hours and a day, also across restarts. Turning it on again tries at once.
- **Turning it off** ends open connections at once.

**What the relay's operator could still do.** They see the name, the network addresses, the times and the sizes, as with apps. They also control the domain. So they could get a certificate of their own for a hub's name, stand in between, and read and use the keys of connections. Our own apps don't have this gap, because they know the hub's key from the QR code.

- **To notice it:** issuers that browsers trust put every certificate on public lists, which <https://crt.sh> searches. `certificates` in `GET /v1/remote` has the serial numbers of all that this hub got there. Another one for this name isn't the hub's. The hub doesn't look by itself yet.
- **What helps against others:** a CAA entry in the domain, which the [relay's page](../relay/README.md#web-addresses-for-hubs) shows. It can't stop the operator, who can change it.
- **To trust nobody:** host the relay yourself, or put the hub behind an address of your own.

## Threat model

**What is protected:** everything that apps and the hub say to each other, and who may use the hub. An app can start agents that run programs, so access to the hub is access to the machines.

| Someone who… | can | can't |
|---|---|---|
| runs or takes over the relay | see when a hub and how many apps are connected, their network addresses and how much they send. With sign-in, also the user's email address and the names of their devices and hubs. Show wrong names in the list. Stop or delay everything. Block pairing for a while with wrong codes. If the user wants to hear when the hub is gone, also see the addresses of their devices at push services and the quiet hours, and send that message at any time or never | read or change anything, pretend to be the hub or an app, learn an app's key, get into the account at the identity provider |
| runs or takes over the relay, and the web address is on | the same for agents outside. Get a certificate for the hub's name, and then read and change what they and the hub say, and use their keys. It can be noticed on the public lists | reach anything but the paths for agents outside |
| finds the hub's web address, such as on those lists | read the agent card, try keys, and use up the room for strangers. Ask to connect, which the user sees in "Needs you", and keep others from asking meanwhile | reach anything else without a key, get in without the code from the user's own browser, make a phone ring unless the user wants that, or take the room of apps |
| steals the key of a connection | with the web address on, use it from anywhere until the user removes it | do more than this connection may |
| takes over the identity provider, or the user's account there | use the relay as the user: see the names of their hubs, open connections to them, and take up their room | reach anything but pairing on a hub. Pairing needs the link |
| has an account of their own at the relay | find only their own hubs | learn whether another person's hub exists |
| sends the user a sign-in link of their own device | use the relay as the user, if the user presses the button without comparing the code | the same as with a taken account |
| reads the relay's file | use the relay as anyone in it, until the file is replaced | read traffic, reach anything but pairing on a hub, use the refresh tokens |
| runs or takes over the [push service](../phones/README.md) of a phone | see when the phone gets something from which hub, and whether it is long. Hold it back. Show notifications of their own | read or make up what the hub says |
| listens on the network | see less than the relay, because HTTPS is around it | the same |
| knows only the hub's address | open connections and see the hub's public key. Use up its room for connections | reach anything but pairing and the paths for runners, each of which asks for a token. Without one, the connection ends after a minute |
| reads a cloud sandbox, such as an agent in it or the service | with a relay that has a sign-in: open connections to this hub until the sandbox has stopped, and use up its room | reach the user's other hubs, see their names, or use the relay as the user |
| steals a runner's token and knows the hub's address | be this machine from anywhere: get its agents' prompts and files, and answer for them | reach another machine's work or anything of the API for apps |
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

**Not protected:** whoever publishes an app can read what that app shows.

## What a person should review

Nothing here has been reviewed by a security expert yet. Do that before the official relay is offered to users. Ours, and so most likely to be wrong:

1. `tunnel_secure.rs`: the two checks of keys and signatures that replace certificates, and the TLS settings.
2. `remote_connection.rs` and `remote_machines.rs`: what someone unknown can reach, whether each of these paths really asks for a token, and how a removed one is cut off.
3. `pair_app` and `add_key`: when a key belongs to an app.
4. `relay_hubs.rs`: who gets which half of a connection, and the limits.
5. `browser_page.rs`, `browser_wire.rs` and `packages/relay-client`: whether a page can get past the checks of `tunnel`.
6. How the private key is stored: the file `remote-key` that only this user can read, without a password.
7. The sign-in at the relay: `relay_provider.rs` checks what the provider says, and trusts HTTPS in place of the token's signature, as the standard allows. `relay_sign_in.rs` ties each sign-in to one browser and one device.
8. Refresh tokens stay the same when they are used. So one that was copied works until somebody signs it out.
9. The push service: `phones_vapid.rs` decides which hub may send, and `phones_seal.rs` protects the phones' tokens.
10. Passes: `relay_passes.rs` and `wait_with_pass` decide whom a pass lets through, and `admitted_machines` in `sandboxes` until when.
11. Abuse of an open relay: it passes on anything for anyone who runs a hub, or something that looks like one.
12. The web address: `remote_strangers.rs` decides what strangers reach and checks keys, and `remote_outside_model.rs` which certificate they see. `remote_issuer.rs` gets it, with the libraries `instant-acme`, `rcgen` and `x509-parser`.
13. `relay_hello.rs` and `relay_door.rs` read what anybody on the internet sends, before anything is known about them.
14. The hub's key for its certificate and its account at the issuer are in the database without a password, like the hub's other secrets.
15. `relay_last_words.rs` sends requests that hubs wrote: whether one can reach into the relay's own network.

## What an app must do

- Make its own key once and keep it in the key store of the device. Never send the private key.
- Read the link, check that the hub has exactly the key in it, and pair on the first connection. Connect again afterwards.
- Sign in when the relay answers with 401: `sign_in` in [tunnel](../tunnel/README.md) does all of it. Open the address in the user's own browser, never inside the app, and show the code next to it. Keep the refresh token in the key store.
- Let the user pick from the hubs that they have paired. `Session::hubs` says which are connected and what they are called. Take the key from the pairing, never from the relay.
- Use HTTP/2 if you can: one connection carries up to 200 requests at once, with events and previews, and a slow one doesn't hold up the others. With HTTP/1.1, use one connection for events and one or more for requests. Each is a new encrypted connection. Pairing is only over HTTP/1.1.
- Connect again with growing waits. `hub_offline` means that the hub's computer is off or has no network.
- After the answer `not_paired`, forget the token and ask the user to scan a new code.
- At home, prefer the hub's own address.

## Not here yet

Runners on the user's own computers elsewhere through a relay with a sign-in, more than one relay at a time, and an official relay. Nothing is deployed.
