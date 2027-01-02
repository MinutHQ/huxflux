# hub

Puts the features together, serves the API, and starts and stops everything. It has no rules about the product.

**Public surface:** `Hub::open`, `Hub::with_tools` and `Hub::run`, `Settings`, `openapi`, and `local_token_file`.

## The API

To build an app with it, start with [GUIDE.md](./GUIDE.md).

[openapi.json](./openapi.json) describes it. A test fails when it is out of date. A running hub serves the same file at `/v1/openapi.json`.

| Path | For |
|---|---|
| `/v1/clients/pair`, `/v1/machines/pair`, `/v1/health`, `/v1/openapi.json` | Anyone |
| `/v1/runner` | Machines, with their own token |
| `/v1/mcp` | Agents, with their own token. For their [tools](../tools/README.md). |
| `/mcp`, `/a2a`, `/.well-known/agent-card.json` | [Outside agents](../connections), with a key that the user made or after signing in |
| `/oauth/…`, `/.well-known/oauth-…` | [Signing in](../connections/README.md#signing-in) for them |
| `/v1/uploads`, `/v1/files` | Paired clients and machines. Each [file](../files) says who may read it. |
| `/common-artifacts/v1` | [Other systems](../exchange), with a key that the user made, and paired clients |
| `/view/…` | Whoever has an address that a client asked for. Shows one [artifact](../artifacts) for an hour. |
| Everything else | Paired clients |

## Rules

- **An endpoint needs a token unless it is in the list above.** A test goes through every endpoint.
- **The key of another system only opens `/common-artifacts/v1`.** `keep_to_artifacts` is around everything, so a new endpoint is closed to it. A test goes through every endpoint here too.
- **The key of an outside agent opens only what is for them.** A test tries it at every other endpoint.
- **Events are never skipped.** A client that reads slowly gets them from the database. One that was away for more than a week, or that knows events this hub doesn't, gets `reset` and loads its data again.
- **`show` on the event stream keeps changed files up to date,** for as long as the client is connected.
- **Every stream ends when the hub stops,** so clients reconnect at once instead of waiting for a timeout.
- Only one hub can use a folder.

## Files

`Settings::home` holds `hub.db`, `hub.lock`, `files/`, and `local-token`: access for programs of the same user on this computer. That is how the first pairing code is made. While the hub runs, `address` says where, such as `http://127.0.0.1:4380`. After a hub that was killed it can be out of date, so ask `/v1/health` first.

`alarm.sealed` and `alarm.key` have what the main program needs to [tell the user](../cli/README.md#crashes) that the hub can't start. The hub writes them again after each change of the notifications.

## Not here yet

- TLS. The hub listens only on this computer by default. For other machines, put it behind something that adds TLS.
