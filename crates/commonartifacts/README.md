# commonartifacts

The Common Artifacts protocol: how an artifact is packed, what is sent over its API, and the rules that every server and client has to follow. [SPEC.md](./SPEC.md) is the draft. This crate uses none of the others here, so it can move to a repository of its own. It sends nothing itself, and saves nothing.

**Public surface**

| Item | What it does |
|---|---|
| `Manifest`, `PackedFile`, `Maker` | What a version consists of |
| `Manifest::seal` | Checks it, and gives its exact bytes and its ID |
| `Manifest::open`, `Manifest::receive` | Read those bytes back, with or without an ID that they must fit |
| `Collection`, `Actor`, `Kept` | What a page saves, and who may add, see, change and remove a record |
| `Access`, `Rights`, `Audience` | What a person and their agents may do with an artifact |
| `next_version`, `check_files`, `Limits::check` | Whether a new version can be saved |
| `Description`, `ArtifactInfo`, `Record` and others in `api.rs` | What is sent |
| `Code`, `Refusal` | Why something was refused |
| `entered`, `api_address`, `elsewhere`, `is_public` | Which addresses a client may use |
| `hears_of_deletion` | Who hears that an artifact is gone, and for whom it never existed |
| `person_here` | The ID of a person in one artifact |
| `check_path`, `is_kind`, `sha256` | Whether a path or a kind is allowed, and a hash |
| `media_type`, `kind_of` | The type of a file by its name, and the kind that opens such a file |

## Rules

- **The ID is the SHA-256 of the manifest's exact bytes.** Store and send these bytes, never the manifest written again.
- **A path is a name, not a place on a disk.** It is relative, uses `/`, and has no `.`, `..`, backslash or control character.
- **Unknown fields are kept,** so a newer version can add some. An unknown right gives nothing.
- **An agent never gets more than its person,** whatever a server says.
- **Check an address twice:** before the request, and with `is_public` for what its name leads to at the moment of connecting.

## Examples

`examples` has manifests with their IDs, kinds, paths, addresses, rules for records, answers and error codes, right and wrong ones, and what agents may do at first. Libraries in other languages test against the same files.
