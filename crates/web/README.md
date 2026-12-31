# web

What every HTTP endpoint shares, so that all features behave the same.

**Owns:** the replies to requests that a client may repeat. Its table is `web_replies`.

**Public surface**

| Item | What it does |
|---|---|
| `Web` | What endpoints need: the store, the signal to stop, and open connections |
| `Failed`, `Problem` | One shape for all errors, with a stable code |
| `Snapshot` | A read, with the number of the event it was accurate at |
| `Command`, `Body` | A change, which can be repeated with the same `Idempotency-Key` |
| `Id`, `Query`, `Reply`, `Created` | Smaller parts of requests and replies |
| `forget_replies` | Removes old replies |

## Rules

- **The reply is saved in the transaction of the change,** so a repeated request is carried out exactly once.
- Failures are not saved. The same key can be tried again.
- A key belongs to who sent it. The same key with other content is an error.
- **Never use `Command` for something secret in a reply,** such as a new token, because the reply is saved. Of the request, only a mark is saved, which says nothing without the hub's key.
