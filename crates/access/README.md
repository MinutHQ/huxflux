# access

Who may connect: pairing codes for machines and apps, the apps themselves, agents of other systems, and other systems that artifacts are exchanged with.

**Owns:** pairing codes, clients and their tokens, connections with their keys, pictures and rights, and artifact keys. Tables start with `access`.

**Public surface**

| Item | What it does |
|---|---|
| `create_pairing_code`, `use_pairing_code` | A code that works once, for ten minutes, for one kind of device |
| `Attempts` | Limits wrong codes, for the whole hub together |
| `pair_client`, `add_client`, `remove_client` | Apps and their tokens |
| `require_client` | Lets only paired clients through, and says who is calling |
| `add_connection`, `change_connection`, `remove_connection` | An agent of another system, with a key, a name, a picture and rights. `GET`, `POST`, `PUT` and `DELETE` under `/v1/connections`. |
| `KeepPicture` | How `routes` checks and keeps a picture. The hub gives it, because files belong to a feature that needs this one. |
| `ask_to_connect`, `allow_connect`, `decline_connect`, `end_connect_requests` | A system asks for a connection, and the user decides at `/v1/connect-requests` |
| `connect_page`, `give_grant` | What the page in the user's browser shows, and the way back to the system |
| `trade_grant`, `renew_tokens`, `revoke_tokens` | The tokens of a system that signed in |
| `Visit`, `authenticate_visit`, `origin`, `challenge` | Who comes to which address, with a key or a token, and how to get one |
| `rights`, `Rights` | What it may do now: repositories, machines, harnesses, access, workers and tokens |
| `authenticate_connection`, `connections`, `connection_name`, `bot_author` | Reads. The last is how a message shows it. |
| `mute_connection`, `is_muted`, `check_not_muted` | In one chat or everywhere. `PUT /v1/connections/{id}/mute`. |
| `until_removed`, `until_key_removed` | For what stays open: returns when a client or an artifact key was removed |
| `add_artifact_key`, `change_artifact_key`, `remove_artifact_key` | The key of a system that artifacts are exchanged with |
| `use_artifact_key`, `artifact_key`, `ArtifactKey` | What it reaches and may do now, and when it was last used |
| `bearer`, `new_token`, `hash_token` | For features with their own tokens |
| `authenticate_client`, `clients` | Reads |

**Events:** `client.added`, `client.removed`, `connection.added`, `connection.changed`, `connection.signed_out`, `connection.removed`, `connect_request.asked`, `connect_request.ended`, `artifact_key.added`, `artifact_key.changed`, `artifact_key.removed`.

## Rules

- Codes and tokens are saved only as hashes. The reply that contains one is not saved either.
- After 20 wrong codes in a minute, even a right one is refused until the minute is over. Guesses at the same moment all count.
- **An artifact key opens only the Common Artifacts address.** The hub checks that around every endpoint (`is_artifact_key`), so a new one is closed to it. Without a choice of the user, it can read, and reaches nothing. Read `artifact_key` in the transaction that acts, so that a change counts at once.
- An app's token opens everything. Don't give it to another system.
- A key of an outside agent opens only what is made for outside agents. It is no client's token, and `Caller::Outside` is never the user.
- **Signing in ends in an ordinary connection,** made when the user allows it. If its system doesn't fetch the tokens within a minute, it is removed again.
- **The user types the code that their own browser shows.** The API never tells it to apps. So a stranger's request can't be allowed by mistake, whatever name it gives itself.
- **At most five requests at once,** each for five minutes, and declined ones count until then. So strangers can't flood the list, but they can keep others from asking for a while.
- **A token opens only the address that it was made for,** for an hour. A refresh token works once, and ends after 90 days without use. If an old one comes back, the system is signed out. The connection stays until the user removes it.
- **Rights are read again by each action that needs them,** in its transaction. So a change counts at once, and so does a removal.
- They are lists of what is allowed. What isn't named isn't allowed.
- A removed connection keeps its name, so that its work still says whose it was.
- **Everything that comes with a key is the bot,** whoever uses it there. The hub can't tell its people apart, so the rights are the limit for all of them.
- **Names from other systems are made harmless** (`harmless_name`): one line, nothing hidden, and never the name of the user or of Huxflux.
- Removing a client also ends its open event streams.
