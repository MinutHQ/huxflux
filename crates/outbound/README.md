# outbound

How the hub reaches servers that its user has named.

**Owns:** nothing in the database. Each feature keeps its own sign-ins, encrypted.

**Public surface**

| Item | What it does |
|---|---|
| `Network` | The clients with the address guard: no private networks, no redirects, no proxies |
| `start`, `finish`, `revoke` | OAuth 2.1 with PKCE, for a client that no server has to know before |
| `App` | What the hub is called there, what it asks for and where the user comes back to |
| `SignIns` | Sign-ins that have begun, in memory. Each works once |
| `Renewals` | Renews a token once, however many need it, in what a feature keeps (`Kept`) |
| `Credentials` | A token and what renews it. Never printed |
| `answer`, `read` | An answer with a limited size, or a `Trouble` |

## Rules

- **Names are looked up when connecting,** and the connection goes to exactly that address. Checking before would leave time to change it.
- **A server on this computer can be reached only if the user entered that.** A name on the internet can't lead here.
- **Nothing that the other server says is passed on,** because an agent could read it. Only codes are.

[Connections](../connections) has its own guard for the addresses of webhooks, because there the user approves one exact address and tests stand in for the names.
