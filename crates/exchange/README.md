# exchange

Artifacts that this hub exchanges with other systems over [Common Artifacts](../commonartifacts/SPEC.md). It is the home of its own artifacts there.

**Owns:** the protocol's API. It has no tables: artifacts, comments and records belong to [`artifacts`](../artifacts), and content to [`files`](../files).

**Public surface**

| Item | What it does |
|---|---|
| `home_routes` | The protocol's API, for other systems of the user |

## This hub as a home

- `/.well-known/common-artifacts` describes it, and the API is at `/common-artifacts/v1`. Each request has the token of a client that the user paired.
- **Nobody hears anything without a valid token,** not even that an address doesn't exist. `sign_in` is around the whole API, and `in_form` gives every error the form of the protocol.
- **The user and their agents get different answers.** Agents elsewhere see only what their own system pushed, until the user decides for an artifact (`PUT /v1/artifacts/{id}/agents`). Whoever doesn't say for whom they ask counts as an agent.
- Files are only sent as downloads that can't run. Pages are shown with a view address, as before.
- An app of this hub uses this API for comments and records of artifacts that have their home here.

## Not here yet

This hub as a client of other servers. Other systems reach this API at home or through the user's own network, not through the relay. Tokens for other systems with fewer rights than an app has. Links for publishing.
