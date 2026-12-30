# linear

Linear, behind the standard in [trackers](../trackers). Only the hub knows this crate.

It needs a personal API key, which goes in the `Authorization` header without a word in front. Everything is one `GraphQL` address, and the key never goes to another one.

- Errors can come with any status, so the ones in the answer are read first. Only the limit for requests has a time to wait for.
- Another comment doesn't always count as a change of the issue, so the newest comment is part of the version.
- A comment has an ID that the hub chose. A repeat is refused.
- An issue in the bin counts as gone.

`tests/` uses a server on the same computer that answers in the form of the official JavaScript package, 104.3.0. **The real service was never contacted.** The package doesn't say in which order comments come, and the limits in the headers may differ.
