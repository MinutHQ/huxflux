# access

Who may connect: pairing codes for machines and apps, the apps themselves, and agent systems outside Huxflux.

**Owns:** pairing codes, clients and their tokens, and connections with their keys and rights. Tables start with `access`.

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
| `until_removed` | For answers that stay open: returns when a client may no longer read them |
| `bearer`, `new_token`, `hash_token` | For features with their own tokens |
| `authenticate_client`, `clients` | Reads |

**Events:** `client.added`, `client.removed`, `connection.added`, `connection.changed`, `connection.removed`.

## Rules

- Codes and tokens are saved only as hashes. The reply that contains one is not saved either.
- After 20 wrong codes in a minute, even a right one is refused until the minute is over. Guesses at the same moment all count.
- A key of an outside agent opens only what is made for outside agents. It is no client's token, and `Caller::Outside` is never the user.
- **Rights are read again by each action that needs them,** in its transaction. So a change counts at once, and so does a removal.
- They are lists of what is allowed. What isn't named isn't allowed.
- A removed connection keeps its name, so that its work still says whose it was.
- Removing a client also ends its open event streams.
