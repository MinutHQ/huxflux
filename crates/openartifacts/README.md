# openartifacts

The package of the Open Artifacts protocol, which is described in [007](../../plans/007-open-artifacts-protocol.md): one manifest that names the files of a version. [SPEC.md](./SPEC.md) is the draft that servers and clients follow. It uses no other crate of ours, so it can move to a repository of its own.

**Public surface**

| Item | What it does |
|---|---|
| `Manifest`, `PackedFile`, `Maker` | What a version consists of |
| `Manifest::seal` | Checks it, and gives its exact bytes and its ID |
| `Manifest::open` | Reads those bytes back, if they fit the ID |
| `check_path` | Whether something can be the path of a file in a package |
| `media_type` | The type of a file by its name |

## Rules

- **The ID is the SHA-256 of the manifest's exact bytes.** Store and send these bytes, never the manifest written again.
- **A path is a name, not a place on a disk.** It is relative, uses `/`, and has no `.`, `..`, backslash or control character.
- **Unknown fields are kept,** so a newer version can add some.

## Not here yet

The API of the draft, viewers inside a package, and shared data.
