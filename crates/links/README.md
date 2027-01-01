# links

Other agent systems that the user has linked by signing in once, and the way to their bots. [SPEC.md](./SPEC.md) describes what such a system has to do.

**Owns:** how to reach each linked system, with its sign-in, where its bots are, and messages on their way to them. Tables start with `links`. That a link exists, who the user is there, and the keys, rights and names of bots belong to [`access`](../access). Messages and tags belong to [`agents`](../agents).

**Public surface**

| Item | What it does |
|---|---|
| `routes` | `/v1/links`, for the user's apps |
| `Links` | Everything that needs a linked system |
| `LinksService` | Brings messages to bots, and tells systems what is new here |
| `agree`, `add_bots`, `end_link` | The commands |
| `link_of` | The link of a bot |
| `Signed`, `EXTENSION` | What a message says about its sender and its tags |

Events: `link.changed` about `link:{id}`. `link.added` and `link.removed` come from `access`.

## Linking

1. `POST /v1/links/sign-in` returns the address where the user signs in. The app listens at `http://127.0.0.1:{port}/links`.
2. `POST /v1/links/sign-in/finish` returns a proposal: who the user is there, which bots there are, and whether they can reach this hub. **Nothing is saved yet.** Without an answer, it is forgotten after ten minutes.
3. `POST /v1/links` with the chosen bots and the rights of each. Their keys go to the other system, and nobody else sees them.

## Rules

- **The user sees both directions before agreeing,** and chooses each bot. A new bot is only offered.
- **The sign-in goes only to the server that the user named,** over the address guard of [`outbound`](../outbound). A bot elsewhere is left out, so it can't get the token.
- **Secrets stay here.** The sign-in and the keys are encrypted in the database. A key is deleted once the other system has it.
- **Both directions end at once:** the user ends the link, the other system does with `DELETE /a2a/link`, or the sign-in doesn't work any more. That a server can't be reached ends nothing.
- **What came from a bot is never the user's word.** It gets into a chat only through `add_bot_answer`, with the bot as the author.
- **Words of a worker are signed as an agent's,** never as the user's.
- **A bot gets what it was tagged in,** and nothing else of the chat.
- **A message arrives once.** It has the ID of its entry, and what waits is in the database. After ten tries in about a quarter of an hour, or after a day of work on it, the user and the worker are told that there is no answer.

## Not here yet

- **Artifacts don't use this link.** They have a sign-in of their own in [`exchange`](../exchange).
- **Files aren't sent to bots,** only their names.
- A bot that is renamed, or has a new picture, keeps the old one until it is linked again.
- [`client.json`](./client.json) has to be published at the address that it names. Until then, no real system can sign this hub in.
