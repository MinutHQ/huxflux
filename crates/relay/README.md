# relay

Connects apps with hubs that have no public address. It passes encrypted bytes on and can read nothing. One small program, with nothing to save and no accounts.

| Request | From | What happens |
|---|---|---|
| `GET /health` | The host | Says that it runs |
| `GET /v1/hub` | A hub, with its own token | Stays open. The relay sends the name of each connection that an app opens |
| `GET /v1/connect/{hub}` | An app | Waits up to ten seconds for the hub's half |
| `GET /v1/accept/{connection}` | The hub | Becomes the other half. Each name works once |

All but the first are WebSockets. A hub's address is the hash of its token, so nobody can take its place, and the relay doesn't have to remember anyone.

## Host it

It is hosted like today's proxy: one process behind something that provides HTTPS, such as the load balancer of a cloud host. The binary is `huxflux-relay`.

| Variable | Meaning | Default |
|---|---|---|
| `HUXFLUX_RELAY_LISTEN` | Where it listens, without HTTPS | `0.0.0.0:8080` |
| `HUXFLUX_RELAY_HUBS` | The addresses of the hubs that may use it. `GET /v1/remote` shows a hub's address | Any hub |
| `HUXFLUX_RELAY_MAX_HUBS` | Hubs at once | 10,000 |
| `HUXFLUX_RELAY_MAX_CONNECTIONS` | Connections of each hub at once | 100 |

- **Only one process.** An app and its hub must reach the same one. More need a load balancer that sends each hub's address to a fixed one.
- **A restart** ends all connections. Hubs and apps connect again, and apps go on from their last event.
- **Limits for each network address** belong in the load balancer, which knows the real address.
- The host must allow WebSockets that stay open. There is a ping every 20 seconds.

Whom to trust with what is described in [remote](../remote/README.md#threat-model).
