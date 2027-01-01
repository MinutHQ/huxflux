# Changes

Until 1.0, a new minor version can break something. **Breaking** marks where you have to change your code.

## 0.1.0, not published yet

The first version: `client`, `format`, `server`, `testing` and `view`.

### Changed since the first preview

For those who already build on it. The commit named here is the last one without the change.

After `f80bb8c`:

- The README says what we learned from a store for comments and saved data on PostgreSQL 16, which passes `hostTests`.
- While many wait for changes of one artifact, the server asks your database once a second for all of them. It was once a second for each. If you have `whenRecordsChange`, nothing changes.
- New: `longestWaitSeconds` of your host, if requests can't stay open for 50 seconds. Nothing changes without it.

After `95a72ea`:

- New: saved data of pages. Add `data` to your host and to `offers`. `hostTests` has the option `data`, `serverTests` checks it if the server has it, the client has `data`, and `answerPage` in `view` lets a page use it. Nothing changes for a host without it.
- The outer page has a new script, and so another header. Send the ones that `outerPage` returns.
- `caller.scopes` says what the token allows, and is there for each request over HTTP. Access is limited to it.
- `cleanUp` also forgets removed records after 30 days.

After `965c625`:

- New: comments. Add `comments` to your host and to `offers`. `hostTests` has the option `comments`, `serverTests` checks them if the server has them, and the client has `comments`. Nothing changes for a host without them.

After `43c5aa5`:

- **Breaking:** agents of the system that pushed an artifact start with exactly `read` and `write`, no longer with everything that the person may do. `agentsAtFirst` gives you this for your store.
- **Breaking:** `list` with a space that the caller can't see fails with `not_found`. It was an empty list.
- **Breaking:** `openFile` with something that isn't a SHA-256 fails with `invalid`. It was `not_found`.
- `getSpace` no longer has to return a space to someone who can only change an artifact in it.
- New code `invalid_range`: a range behind the end of a file is now refused with problem details.
- `serverTests` checks all of this, and that errors always have the same form. A server that passed before can fail now.

After `c152c9d`:

- **Breaking:** `missing` and `upload` take `{ space }` or `{ artifact }` instead of a space.
- New: `client`, `serverTests`.
