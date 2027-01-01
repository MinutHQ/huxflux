# access

Who may connect: pairing codes for machines and apps, the apps themselves, agent systems outside Huxflux and their bots, and other systems that artifacts are exchanged with.

**Owns:** pairing codes, clients and their tokens, connections with their keys and rights, links with other systems and their bots, and artifact keys. Tables start with `access`.

**Public surface**

| Item | What it does |
|---|---|
| `create_pairing_code`, `use_pairing_code` | A code that works once, for ten minutes, for one kind of device |
| `Attempts` | Limits wrong codes, for the whole hub together |
| `pair_client`, `add_client`, `remove_client` | Apps and their tokens |
| `require_client` | Lets only paired clients through, and says who is calling |
| `add_connection`, `change_connection`, `remove_connection` | An outside agent with its own key and rights. `GET`, `POST`, `PUT` and `DELETE` under `/v1/connections`. |
| `rights`, `Rights` | What it may do now: repositories, machines, harnesses, access, workers and tokens |
| `authenticate_connection`, `connections`, `connection_name` | Reads |
| `add_link`, `remove_link`, `link`, `links` | Another system that the user has signed in to, and who they are there. Removing it ends the keys of all its bots. |
| `drop_unlisted` | Ends the keys of bots that their system no longer lists |
| `add_bot`, `bots_of`, `bot_author` | A bot of a linked system. It is a connection with its own key and rights, and has a system, a description and a picture too. |
| `change_writers`, `writer` | Whose words a bot may bring: only the user's, those of chosen people, or everyone's. `PUT /v1/connections/{id}/writers`. |
| `mute_connection`, `is_muted`, `check_not_muted` | In one chat or everywhere. `PUT /v1/connections/{id}/mute`. |
| `until_removed`, `until_key_removed` | For what stays open: returns when a client or an artifact key was removed |
| `add_artifact_key`, `change_artifact_key`, `remove_artifact_key` | The key of a system that artifacts are exchanged with |
| `use_artifact_key`, `artifact_key`, `ArtifactKey` | What it reaches and may do now, and when it was last used |
| `bearer`, `new_token`, `hash_token` | For features with their own tokens |
| `authenticate_client`, `clients` | Reads |

**Events:** `client.added`, `client.removed`, `connection.added`, `connection.changed`, `connection.removed`, `link.added`, `link.removed`, `artifact_key.added`, `artifact_key.changed`, `artifact_key.removed`.

## Rules

- Codes and tokens are saved only as hashes. The reply that contains one is not saved either.
- After 20 wrong codes in a minute, even a right one is refused until the minute is over. Guesses at the same moment all count.
- **An artifact key opens only the Common Artifacts address.** The hub checks that around every endpoint (`is_artifact_key`), so a new one is closed to it. Without a choice of the user, it can read, and reaches nothing. Read `artifact_key` in the transaction that acts, so that a change counts at once.
- An app's token opens everything. Don't give it to another system.
- A key of an outside agent opens only what is made for outside agents. It is no client's token, and `Caller::Outside` is never the user.
- **Rights are read again by each action that needs them,** in its transaction. So a change counts at once, and so does a removal.
- They are lists of what is allowed. What isn't named isn't allowed.
- A removed connection keeps its name, so that its work still says whose it was.
- **A bot of a link says who wrote each message,** and one that doesn't say it is refused. Everyone but the linked person is a guest. A person is known by their ID, never by their name.
- **Names from other systems are made harmless** (`harmless_name`): one line, nothing hidden, and never the name of the user or of Huxflux.
- A key that the user gave away without a link speaks for nobody, so what it says about people isn't believed.
- Removing a client also ends its open event streams.
