# Changes

Until 1.0, a new minor version can break something. **Breaking** marks where you have to change your code.

## 0.1.0, not published yet

The first version: `client`, `format`, `server`, `testing` and `view`.

### Changed since the first preview

For those who already build on it. The commit named here is the last one without the change.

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
