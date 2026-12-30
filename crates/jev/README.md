# jev

Two connections for the standard in [decisions](../decisions). Only the hub knows this crate.

| Decider | Where it runs | Needs |
|---|---|---|
| `kev` | The user runs it | Its address, and a key if it wants one |
| `jev` | A hosted service | A key |

Both get `POST /v1/systemone` with one question of the type `choice`. The form comes from the service's official JavaScript package. For `kev` no published description was found, so that it is the same is an assumption.

- A redirect is never followed, because it leads to an address that nobody chose.
- It is asked once. Trying again would take longer than the user wants to wait.
- Errors have neither the key nor the address.

`tests/` uses a server on the same computer. The real service is never contacted.
