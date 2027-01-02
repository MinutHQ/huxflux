# relay

Connects apps with hubs that have no public address. It passes encrypted bytes on and can read nothing. One small program, which people can be asked to sign in to.

| Request | From | What happens |
|---|---|---|
| `GET /health` | The host | Says that it runs |
| `GET /v1/hub` | A hub, with its own token | Stays open. The relay sends the name of each connection that an app opens |
| `GET /v1/connect/{hub}` | An app, or a machine with a pass | Waits up to ten seconds for the hub's half |
| `GET /v1/accept/{connection}` | The hub | Becomes the other half. Each name works once |
| `GET /v1/hubs` | Someone who signed in | Their own hubs that are connected, with name and version |
| `POST /v1/oauth/device`, `/token`, `/revoke` | A hub or an app | Signing in, renewing and signing out |
| `/sign-in` | A browser | Asks whether to sign that device in, and goes to the identity provider |

A second port can take [ordinary HTTPS connections to hubs](#web-addresses-for-hubs).

The three about connections are WebSockets. A hub's address is the hash of its token, so nobody can take its place.

## Who may use it

Whoever hosts it has to choose. Without a choice it doesn't start.

| Choice | For |
|---|---|
| `--hubs <address>,…` | Your own hubs, without sign-in. `GET /v1/remote` of a hub shows its address |
| `--issuer … --users example.com,friend@example.org` | People who sign in. Each reaches only their own hubs |
| `--hubs any` or `--users any` | Everyone. You then pay for the traffic of strangers |

## Sign-in

There are no passwords here. People sign in at a standard identity provider with OpenID Connect, which the relay finds with discovery.

1. A hub or app asks for a sign-in ([RFC 8628](https://www.rfc-editor.org/rfc/rfc8628)) and gets an address and a short code.
2. The person opens the address anywhere, compares the code, and signs in at the provider.
3. The device asks every two seconds, and gets an access token for an hour and a refresh token.

- **Whoever the provider names by the same ID is the same person,** also after their email address changed. The address only decides whether they may use the relay, and it must be verified.
- **A domain allows exactly itself,** and no domain below it. Google verifies addresses of other domains only once, so for a domain the account must also be managed by it (`hd`). Without Google Workspace, name each address.
- **Refresh tokens** are saved as hashes. They end after 90 days without use, and being connected is use. Each person can have 50 devices.
- **Signing out** ends the device's connections at once. `huxflux-relay sign-out <email>` ends all of a person, within a minute, while the relay is running. Take them off `--users` too, or they can sign in again.
- **An account that was closed at the provider** keeps its devices here until you sign it out.
- **Someone else's hub** gets the same answer as one that isn't there.
- **Starting a sign-in saves nothing,** so many of them can't fill the relay. A restart in the middle loses none.

**Passes for machines.** A runner in a cloud sandbox can't sign in, and must not get the user's sign-in. So its hub gives it a pass of its own, and tells the relay the hashes of all that work now, at most 200. A pass opens connections to this one hub. It can't list hubs, sign in or act as a hub. The relay keeps the hashes in memory only. Once the hub leaves one out, its connections end. They also end when the hub is signed out.

Being signed in **never gives access to a hub**. For that, a device needs the link or QR code from the hub once.

## Host it

One process behind something that provides HTTPS, such as the load balancer of a cloud host. The program is `huxflux-relay`.

| Variable | Meaning | Default |
|---|---|---|
| `HUXFLUX_RELAY_LISTEN` | Where it listens, without HTTPS | `0.0.0.0:8080` |
| `HUXFLUX_RELAY_HUBS` | Without sign-in: the addresses of the hubs that may use it, or `any` | |
| `HUXFLUX_RELAY_ISSUER` | With sign-in: the identity provider | |
| `HUXFLUX_RELAY_CLIENT_ID`, `HUXFLUX_RELAY_CLIENT_SECRET` | What the provider gave you. The secret can't be an argument | |
| `HUXFLUX_RELAY_URL` | Where people reach the relay, with `https` | |
| `HUXFLUX_RELAY_USERS` | Email addresses and domains, or `any` | |
| `HUXFLUX_RELAY_FILE` | Who is signed in, and the relay's own secret. Only with sign-in | `relay.db` |
| `HUXFLUX_RELAY_AWAY_MINUTES` | How long a hub is away before [its user's devices are told](#when-a-hub-is-gone). 0 tells nobody | 10 |
| `HUXFLUX_RELAY_PUSH_ANYWHERE` | Also sends to push services in the relay's own network. Only if all hubs are yours | `false` |
| `HUXFLUX_RELAY_MAX_HUBS` | Hubs at once | 10,000 |
| `HUXFLUX_RELAY_MAX_HUBS_EACH` | Hubs of each person at once | 50 |
| `HUXFLUX_RELAY_MAX_CONNECTIONS` | Connections of each hub at once | 100 |
| `HUXFLUX_RELAY_HUB_DOMAIN` | Gives hubs [web addresses](#web-addresses-for-hubs) below this domain. With a port if it isn't 443 | |
| `HUXFLUX_RELAY_HUB_LISTEN` | Where strangers come for these | `0.0.0.0:443` |
| `HUXFLUX_RELAY_OTHER_NAMES` | Where connections there go that are for another name, such as `127.0.0.1:8443` | |
| `HUXFLUX_RELAY_MAX_STRANGERS` | Of strangers, for each hub at once | 50 |
| `HUXFLUX_RELAY_MAX_EACH_ADDRESS` | Of strangers, for each network address at once | 100 |

**With Google:**

1. In the Google Cloud console, open a project and set up the consent screen. "Internal" is enough for one Workspace.
2. Create an OAuth client of the type "Web application". Its only redirect address is `https://relay.example.com/sign-in/callback`.
3. Start the relay with `HUXFLUX_RELAY_ISSUER=https://accounts.google.com`, the client ID, the secret, the address and the users.

Another provider works the same way if it has discovery and puts `email` and `email_verified` into the ID token.

- **Only one process.** An app and its hub must reach the same one. More need a load balancer that sends each person to a fixed one.
- **Keep the file on a disk that stays,** and don't share it. Whoever reads it can use the relay as anyone in it, but can't read traffic or open a hub. Without the file everybody signs in again. To end all access tokens too, delete it and start again.
- **A restart** ends all connections. Hubs and apps connect again, and apps go on from their last event.
- **Limits for each network address** belong in the load balancer, which knows the real address. Also limit `/v1/oauth/` and `/sign-in` there.
- The host must allow WebSockets that stay open. There is a ping every 20 seconds.

**What it needs:** with 1,000 hubs and 3,000 open connections, about 120 MB: 10 KB for each hub and 36 KB for each connection. A round trip of 1 KB through it takes 0.06 ms, when both ends are on the same computer. Measure it again with `cargo test -p huxflux-relay --release -- --ignored --nocapture`.

## When a hub is gone

A computer that is off can't say so. So a hub whose user wants that leaves a message here while it is connected, one for each phone or browser. It is encrypted for the device and signed by the hub, ready to be sent to a push service. If the hub stays away for ten minutes, the relay sends it, whatever the reason was. When the hub is back, it hears that and takes the message back.

- **Once for each absence.** A push service that doesn't answer is tried five times.
- **Not in the user's quiet hours.** The hub says when they are, and the message waits until they end.
- **For twelve hours.** After that, the hub's signature has ended. The hub leaves a new one every hour.
- **Kept in memory only.** If the relay restarts while a hub is away, nobody is told.
- **Against abuse:** 20 devices for each hub, 20,000 messages for all that are away, and only push services on the internet. The relay follows no redirects.
- **The relay learns** the addresses of the devices at their push services, and the quiet hours. It can send the message too early or not at all, but can't read or change it, or make up another.

## Web addresses for hubs

Other agent systems can't speak our encryption. For them, the relay can give each hub an address such as `https://4f0c….hubs.example.com`, which any HTTPS client can open. The encryption ends at the hub. The relay reads only the name at the start of a connection and passes the bytes on. Without `HUXFLUX_RELAY_HUB_DOMAIN` it gives none, and everything else works as before.

**What the host needs:**

1. **Port 443 without anything in front that ends HTTPS.** A server of your own can do that, and so can a load balancer that passes TCP on and keeps the client's network address. A host that only offers HTTPS can't.
2. **A DNS entry for every name below the domain,** `*.hubs.example.com`, that leads there. The relay needs no certificate for it.
3. **A domain for nothing else.** Each user decides what their hub answers there, so it should share no cookies and no good name with your website. Best is a domain of its own.
4. **A CAA entry** that lets only one issuer give out certificates, and only with the challenge that hubs use: `hubs.example.com. CAA 0 issue "letsencrypt.org; validationmethods=tls-alpn-01"`. Leave it out if users may choose another issuer.

**One port for both:** with one network address, let the relay have port 443, and let whatever provides HTTPS for the relay's own address listen elsewhere, such as Caddy on `127.0.0.1:8443`. `HUXFLUX_RELAY_OTHER_NAMES=127.0.0.1:8443` sends it every connection for another name, unchanged. It then sees the relay's network address in place of the client's, so limits for each address no longer work there. With two addresses this isn't needed.

**Issuers have limits for a whole domain.** Let's Encrypt gave out 50 new certificates a week for each registered domain when this was written. Renewals don't count. So more than 50 hubs a week can't start with one domain, until you ask Let's Encrypt for a higher limit. Check the current numbers first.

**Against abuse,** besides the limits above:

- A stranger has five seconds and 16 KB to say a name. A connection without one gets the answer for an unknown name. If the real name is encrypted (ECH), the relay goes by the open one.
- 1,000 connections can be in that state, 50 for each network address. Each address can open 300 a minute. All hubs together have room for 5,000 strangers. With IPv6, a /64 network counts as one address. For other names there is only a limit of 1,000 for each address.
- A hub that is away, didn't turn this on or never existed gets the same answer, a TLS alert.
- Strangers use none of the room for apps.

Whom to trust with what is described in [remote](../remote/README.md#threat-model).

**Today's proxy** in `apps/proxy` stays as it is for today's server, and is deleted with it. It has the same sign-in, but can read everything, so the two don't share data. People sign in once more.
