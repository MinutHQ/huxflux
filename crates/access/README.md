# access

Who may connect: pairing codes for machines and apps, and the apps themselves.

**Owns:** pairing codes, clients and their tokens. Tables start with `access`.

**Public surface**

| Item | What it does |
|---|---|
| `create_pairing_code`, `use_pairing_code` | A code that works once, for ten minutes, for one kind of device |
| `Attempts` | Limits wrong codes, for the whole hub together |
| `pair_client`, `add_client`, `remove_client` | Apps and their tokens |
| `require_client` | Lets only paired clients through, and says who is calling |
| `until_removed` | For answers that stay open: returns when a client may no longer read them |
| `bearer`, `new_token`, `hash_token` | For features with their own tokens |
| `authenticate_client`, `clients` | Reads |

**Events:** `client.added`, `client.removed`.

## Rules

- Codes and tokens are saved only as hashes. The reply that contains one is not saved either.
- After 20 wrong codes in a minute, even a right one is refused until the minute is over. Guesses at the same moment all count.
- Removing a client also ends its open event streams.
