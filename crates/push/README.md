# push

Two ways to reach the user's devices, for the standard in `crates/notifications`. Only the hub knows this crate.

| Way | Standard | Who can read it |
|---|---|---|
| `web_push` | [RFC 8030](https://www.rfc-editor.org/rfc/rfc8030), encrypted as [RFC 8291](https://www.rfc-editor.org/rfc/rfc8291) says, signed as [RFC 8292](https://www.rfc-editor.org/rfc/rfc8292) says | Only the device |
| `webhook` | JSON, signed as [Standard Webhooks](https://www.standardwebhooks.com) says | The receiver, and the network if its address starts with `http:` |

The cryptography comes from `aws-lc-rs`, which the hub uses for TLS as well. Only the order of the steps is ours, and it is tested with the examples of the standards.

**Every message is filled up** to one of two sizes, and the larger one still fits into what Apple allows. An `idempotency-key` stays the same when a message is tried again, so that a service can tell.

**What a push service learns:** when a device gets a message, whether it is a long one, and that two messages are about the same thing.

**The hub's key** is the file `push-key` in its folder. If it is lost, every browser must be added again.

## Rules

- A redirect is never followed, because it leads to an address that nobody checked.
- A success with `push-skipped` means that the service left the message out. It isn't tried again, and the user sees no problem.
- 404 and 410 mean that the device is gone. 408, 429 and 5xx are tried again, after `Retry-After` if there is one. Everything else is final.
- A webhook gets `webhook-id` with `:taken_back` at its end for the second message about the same thing.

## Tests

`tests/` sends to servers on the same computer, and decrypts with code written from the standard. No real push service is ever contacted.
