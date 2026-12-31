# Open Artifacts for TypeScript

Libraries for [Open Artifacts](../../crates/openartifacts/SPEC.md), a protocol for exchanging artifacts between systems. No dependencies, MIT licence. Not published yet.

| Import | For | State |
|---|---|---|
| `open-artifacts/format` | Making and reading manifests, and checking files | Done |
| `open-artifacts/server` | Being a home for artifacts | **The interface.** The functions and the HTTP handler come next. |
| `open-artifacts/testing` | A host in memory. Later also tests for your host and for any server. | The host's two stores |
| `open-artifacts/view` | Showing a stranger's page safely, and telling before if this browser can do it | Not yet |
| `open-artifacts/client` | Using artifacts of other systems | Not yet |

It runs on Node 22 or newer. The parts for browsers will never load the server part.

## Format

```ts
import { describeFile, makeManifest, readManifest } from "open-artifacts/format"

const page = await describeFile("index.html", html)
const { id, bytes } = makeManifest({ title: "Sales", text: "Sales per region.", files: [page] })

const { manifest } = readManifest(bytes, id)
```

| Item | What it does |
|---|---|
| `makeManifest` | Checks everything, and returns the exact bytes and the ID. `kind` and `entry` follow from the files if you leave them out. |
| `readManifest` | Checks everything, and also the ID if you give one. Unknown fields stay. |
| `describeFile`, `hashContent` | Hash a file. A stream is never completely in memory. |
| `checkedContent` | Goes between a stream and where you save it. Fails if the size or the hash is wrong. |
| `mediaTypeOf`, `kindOf`, `KINDS` | The type by a file's name, and the kind by its type |
| `pathProblem` | Why something can't be a path in an artifact |
| `ManifestError` | Has all problems with their field, a rule for programs and a text for people and agents: `files[2].path: must not contain ".."` |

- **Save and send `bytes`,** never the manifest written again.
- **JSON that systems read differently is refused,** such as a field that is there twice. Otherwise one system could show another title than the next one.
- A `kind` that isn't known is refused when you make a manifest, but not when you read one.
- Results are the same as those of the library for Rust.

## Being a home

You give the SDK an `ArtifactHost`. It has your people, access, database and file storage. The SDK has the rules.

| You | The SDK |
|---|---|
| Know who someone is and what they may do | Asks you on every call, and refuses what isn't allowed |
| Save rows, each function all or nothing | Checks manifests, hashes, sizes and limits before you get them |
| Save bytes | Decides who can have them |
| Choose the ID, the owner and the first access of a new artifact | Fills in who did it, and gives each artifact other IDs for people |

| Type | What it is |
|---|---|
| [`ArtifactHost`](./src/server/host.ts) | Everything together. `HttpHost` adds what other systems need, such as checking a token. |
| [`Caller`](./src/server/people.ts) | Who asks: a person, or an agent for a person. `system` is there if the request came from another system. |
| [`Access`](./src/server/people.ts) | What the person may do, what their agents may do, and whether this caller may delete |
| [`ArtifactStore`](./src/server/store.ts) | Your database |
| [`FileStore`](./src/server/files.ts) | Your file storage. It only saves, returns and deletes bytes. |

[`MemoryStore`](./src/testing/memory-store.ts) is a complete, small example of the rules.

### Access

- `getArtifact` and `listArtifacts` return each artifact together with the caller's access. So you need one query, and a list never asks once for each row. Both must give the same answer.
- `can` is always about the person, and `agents` about their agents, whoever asks. The SDK uses the right one.
- **`agents` depends on where the agent comes from.** If `caller.system` is missing, it's your own agent, and your own rules count. If it's there, start with nothing. The exception is the system that pushed the artifact, for the person who pushed it: save `caller.system.id` with a new artifact.
- `mayDelete` is separate from `write`, so that an editor can't erase what others made.
- With `caller` `null`, return only what is public. This happens only if you offer `public`.

### Publishing

`addVersion` checks in this order, in the same step as the save. Two editors who start from the same version can't both succeed.

| | Answer | When |
|---|---|---|
| 1 | `gone` | The artifact or this version was deleted |
| 2 | `unchanged` | It is the current version already |
| 3 | `conflict` | `basedOn` isn't the current version |
| 4 | `missing_files` | Some files aren't there |
| 5 | `added` | Otherwise |

`createArtifact` looks at the key first. A key belongs to one person, and is saved together with the artifact.

| | Answer | When |
|---|---|---|
| 1 | `gone` | The artifact of this key was deleted |
| 2 | `key_reused` | The key was used for another manifest or space. The client gets `invalid`. |
| 3 | `repeated` | The key was used for the same. Returns the first artifact as it is now. |
| 4 | `missing_files` | Some files aren't there |
| 5 | `created` | Otherwise |

### Files

Each upload has a key of its own, chosen by the SDK. Your database knows which key has which content.

```
startUpload ─▶ FileStore.put ─▶ finishUpload ─▶ createArtifact or addVersion
 a row exists    bytes are saved   it can be used    a version uses it
```

- **Nobody reads a file before `finishUpload`,** so an interrupted upload does no harm. Its row is there already, so it gets cleaned up.
- **`finishUpload` says `duplicate`** if the scope has the same content already. Note the caller at the row that stays. The SDK deletes the new bytes.
- **`keepFiles` finds and renews in one step.** `missing` uses it, and so does each publish. So nothing disappears between the question and the push.
- **Saving a version removes the notes** that this person is about to use its files. Otherwise deleting the version would leave them there for a day.
- **Cleaning up has three steps:** `markUnusedFiles`, then `FileStore.delete`, then `forgetFiles`. If it stops in between, the next run goes on. A marked file never comes back: the same content gets a new key.
- **Choose `fileScope` by who must stay apart,** such as one for each customer. An artifact can't move to a space with another scope without copying its files.

You will call one function for cleaning up on your own schedule.

### What the database needs

Any database with transactions works. These tables are a suggestion:

| Table | Columns | Unique |
|---|---|---|
| `artifacts` | `id`, `space`, `owner`, `current`, `title`, `kind`, `updated_at`, `updated_by…`, `created_by…`, `created_system`, `visible_to`, `deleted_at`, `deleted_by…` | `id` |
| `versions` | `artifact`, `version`, `manifest` as bytes, `deleted` | `artifact`, `version` |
| `history` | `position`, `artifact`, `version`, `based_on`, `by…`, `created_at` | `position` |
| `files` | `key`, `scope`, `sha256`, `size`, `state`: `unfinished`, `ready` or `unused` | `key`, and `scope`, `sha256` where `state` is `ready` |
| `version_files` | `artifact`, `version`, `key` | All three |
| `file_uses` | `key`, `person`, `by_agent`, `at` | `key`, `person`, `by_agent` |
| `creation_keys` | `person`, `key`, `request`, `artifact` | `person`, `key` |

`by…` is a person's ID, and for an agent its ID, name and system. An agent of another system has no ID, so save its name. Your own sharing tables come in addition.

**Where it can go wrong**

- **Save the manifest as bytes,** not as JSON. A database that writes JSON again changes the ID.
- **The same version can be in the history twice,** so `version` alone is no key there.
- **Lock the artifact's row first** in `addVersion`, `deleteVersion` and `deleteArtifact`, such as with `SELECT … FOR UPDATE`, and check after that.
- **Cleaning up can overtake a push.** In PostgreSQL, one statement that marks files "where no version uses them" can miss a version that is being saved. Lock the rows in `files` first, and look for uses in a second statement. Saving a version, `keepFiles` and deleting have to lock the same rows. Always lock in the order of `key`, or two of them can block each other.
- **Two uploads of the same content can finish at once.** The unique index on `files` decides: the second one is a `duplicate`.
- **Two requests with the same key can arrive at once.** The unique index on `creation_keys` decides: the second one then reads what the first has saved.
- **Cursors need the full precision of your database.** A JavaScript `Date` has only milliseconds, so rows with almost the same time would be skipped. Put the `id` in as well.
- **`deleteArtifact` keeps** the ID, `created_by`, `deleted_by` and the key, for at least 30 days. Title, manifests and everything else are erased. Comments and saved data will be in the same transaction, so keep them in the same database.

### Refusing something yourself

Throw an `ArtifactError` in any function, such as `new ArtifactError("too_large", "Your team has no space left.")`. The caller gets this code and text. Other errors are passed to `onError`, and the caller only gets `internal`.

## Later, without changing this

Optional additions to `ArtifactHost` and `FileStore`: comments, saved data of pages, and addresses for sending files straight to your storage. A host without them stays valid.

## Development

`pnpm --filter open-artifacts test`, `typecheck` and `build`. Inside this repository, the sources are used without a build. A package made with `pnpm pack` has JavaScript and types.
