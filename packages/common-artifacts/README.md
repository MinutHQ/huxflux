# Common Artifacts for TypeScript

Libraries for [Common Artifacts](https://github.com/MinutHQ/huxflux/blob/HEAD/crates/commonartifacts/SPEC.md), a protocol for exchanging artifacts between systems. No dependencies, MIT licence. Not published yet.

Its tests use the [same examples](https://github.com/MinutHQ/huxflux/tree/HEAD/crates/commonartifacts/examples) as the library for Rust.

| Import | For | State |
|---|---|---|
| `@common-artifacts/sdk/format` | Making and reading manifests, and checking files | Done |
| `@common-artifacts/sdk/server` | Being a home for artifacts | Done |
| `@common-artifacts/sdk/testing` | Tests for your own host and for any server, and a host in memory | Done |
| `@common-artifacts/sdk/view` | Showing a stranger's page safely, and telling before if this browser can do it. Letting a page save data | Done |
| `@common-artifacts/sdk/client` | Using artifacts of other systems | Done |

It runs on Node 22 or newer. `format`, `view` and `client` need nothing from Node, and never load the server part.

## Format

```ts
import { describeFile, makeManifest, readManifest } from "@common-artifacts/sdk/format"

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

## Showing a page

An `html` artifact is a stranger's code. It gets an origin that nobody else has, and no network. Your server answers for three addresses, after its own access check:

```
app ─▶ frame: outerPage ─▶ frame: pageFile
       decides where the     the artifact's page. It can use scripts
       inner frame may go    and its own files, and nothing else
```

```ts
import { outerPage, pageFile, probeFile } from "@common-artifacts/sdk/view"

// The key is short-lived, and only works for this version.
const folder = `https://view.example.com/${key}/files/`

// GET /{key}/
const { html, headers } = outerPage(manifest, { folder, embedder: "https://app.example.com/" })
return new Response(html, { headers })

// GET /{key}/files/{path}
return pageFile({ manifest, path, folder, allowedHosts, request, open: (file, part) => read(file.sha256, part) })

// GET /probe/{path}, without a sign-in
return probeFile(path, "https://view.example.com/probe/")
```

```ts
import { canShowPages, watchPage } from "@common-artifacts/sdk/view"

if (await canShowPages("https://view.example.com/probe/")) {
  frame.setAttribute("sandbox", "allow-scripts")
  frame.src = `https://view.example.com/${key}/`
  watchPage(frame, ({ why, address }) => showAsText(why, address))
}
```

**What you have to do**

- **Send all headers as they are,** also with errors. Add none that allow more, and set no cookies.
- **Never answer with a redirect in `folder`.** Browsers check only the host of its target, not the path. Get the file from your storage and pass it on.
- **Put nothing else in `folder`.** A page can read everything in it.
- **Use a host without your app and its API.** The rules also hold on the same host, but another one is a second lock.
- **`allowedHosts` are those that this person has allowed,** never just the manifest's `network`. An allowed host can get everything that the page knows.
- **What `watchPage` tells comes from the page.** Show it as text, never as a link.
- The policy of your own app has to allow a frame from the host of the pages.

### Pages that save data

If the manifest has `data`, the page can ask your app for it:

```ts
import { answerPage } from "@common-artifacts/sdk/view"

const stop = answerPage(frame, {
  artifactId: artifact.id,
  collections: manifest.data ?? {},
  data, // `client.data`, or five functions of yours that ask your own server
  can: artifact.can,
  me: { id: artifact.me, name },
  hasAgreed, // from an earlier visit
  ask: async () => askThePerson("This page wants to save something. Others will see your name and what it saves."),
})
```

- **Call `stop` before the frame shows something else.** The browser can't tell you which page a message comes from, only which frame.
- `ask` is called once, before the page saves something for the first time. Save the yes for this person and artifact. Until then, the page doesn't get the name.
- It passes on changes of others, tries again if the connection is lost, and tells the page to load again if it missed some.
- **A page chooses what it saves,** also after a yes. Records are never instructions for an agent.
- Without `answerPage`, a page gets no answer and goes on without data.

An address that could add something to a security header is refused: it needs `https` (or this computer), a name or an IPv4 address, a plain path and a `/` at its end.

**Not every browser can enforce everything**

| | Chromium with `Connection-Allowlist` | Other browsers |
|---|---|---|
| Reading your app, its storage or its token | Stopped | Stopped |
| Loading from other hosts, and leaving the page | Stopped | Stopped |
| Sending something out with WebRTC, or by looking up a name | Stopped | **Possible** |

- `canShowPages` finds out by trying it, in the same isolation as a page. It takes two to ten seconds, so ask early and remember the answer for this visit. The name of a browser says little.
- **It says no whenever it can't tell,** such as when WebRTC is turned off or the probe can't be reached.
- **If it says no, ask the person first.** Say that this page could send what it shows to someone. Or show `text` and `preview`.
- Tried in Chromium 159, also without the new header. Firefox and Safari weren't tried. Web views in apps need their own test.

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
| [`ArtifactHost`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/host.ts) | Everything together. `HttpHost` adds what other systems need, such as checking a token. |
| [`Caller`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/people.ts) | Who asks: a person, or an agent for a person. `system` is there if the request came from another system. `context` is yours. |
| [`Access`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/people.ts) | What the person may do, what their agents may do, and whether this caller may delete |
| [`ArtifactStore`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/store.ts) | Your database |
| [`CommentStore`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/comment-store.ts) | Comments, if you have them |
| [`RecordStore`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/record-store.ts) | What pages save, if they can |
| [`FileStore`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/server/files.ts) | Your file storage. It only saves, returns and deletes bytes. |

[`MemoryStore`](https://github.com/MinutHQ/huxflux/blob/HEAD/packages/common-artifacts/src/testing/memory-store.ts) is a complete, small example of the rules.

### Using it

```ts
import { createArtifacts, createHandler } from "@common-artifacts/sdk/server"

const artifacts = createArtifacts(host) // for your own app
const answer = createHandler(host) // for other systems: Request in, Response out

const { result, artifact } = await artifacts.publish(caller, {
  space: "team",
  title: "Sales",
  text: "Sales per region.",
  files: [{ path: "index.html", content: html }],
})
await artifacts.publish(caller, { artifact: artifact.id, basedOn: artifact.current, title, text, files })
```

| Function | |
|---|---|
| `publish` | Creates an artifact or adds a version, and sends only files that aren't there yet |
| `list`, `get`, `listSpaces`, `listVersions`, `readVersion`, `openFile` | For reading. Without a caller, only what is public. |
| `missing`, `upload`, `create`, `addVersion` | The steps of `publish`, if the files come from somewhere else |
| `deleteVersion`, `deleteArtifact` | Erase it for good, together with files that nothing else uses |
| `listComments`, `addComment`, `changeComment`, `deleteComment` | Only if the host has `comments` |
| `listRecords`, `recordChanges`, `addRecord`, `changeRecord`, `removeRecord` | Only if the host has `data` |
| `cleanUp` | **Call it on a schedule, such as every hour.** It removes unfinished uploads and files that nobody used within a day, and forgets deleted artifacts after 30 days. |

- What isn't allowed fails with an `ArtifactError`. Its `code` says why.
- An artifact that the caller can't see is `not_found`. Only those who created or deleted one hear that it's `gone`.
- After a `conflict`, read the current version and try again. Never repeat it with the new `basedOn` alone, or you overwrite what someone else did.
- `missing` and `upload` take `{ space }` for a new artifact, which needs `canPush`, or `{ artifact }` for its next version, which needs `write`. So an editor doesn't have to see the space.

**The handler** answers `/.well-known/common-artifacts` and everything below `api`. It never throws. It needs a server that passes on streams, and no body parser before it. For `node:http`:

```ts
async function handle(from: IncomingMessage, to: ServerResponse) {
  const { method = "GET", headers } = from
  const hasBody = method !== "GET" && method !== "HEAD"
  const request = new Request(`https://agents.example.com${from.url}`, {
    method,
    headers: headers as Record<string, string>,
    ...(hasBody && { body: Readable.toWeb(from) as ReadableStream, duplex: "half" }),
  })
  const response = await answer(request)
  to.writeHead(response.status, Object.fromEntries(response.headers))
  if (response.body) await pipeline(Readable.fromWeb(response.body), to)
  else to.end()
}
```

Limiting how often someone can ask is up to you. Throw `rate_limited` in `authenticate`, or do it before.

### Access

- `getArtifact` and `listArtifacts` return each artifact together with the caller's access. So you need one query, and a list never asks once for each row. Both must give the same answer.
- `can` is always about the person, and `agents` about their agents, whoever asks. The SDK uses the right one.
- **`agents` depends on where the agent comes from.** If `caller.system` is missing, it's your own agent, and your own rules count. If it's there, start with `agentsAtFirst(can, isPushedByThem)`: `read` and `write` for the system that pushed the artifact, for the person who pushed it, and nothing for all others. So save `caller.system.id` with a new artifact. Whoever manages it can change that, also to nothing.
- `mayDelete` is separate from `write`, so that an editor can't erase what others made.
- `getSpace` returns `null` for a space that the caller can't see, also if they can see an artifact in it. Asking for the artifacts of such a space is `not_found`.
- With `caller` `null`, return only what is public. This happens only if you offer `public`.

**`context` is yours.** Use it if access depends on more than the person, such as on the customer or the conversation that a request belongs to. The SDK passes it unchanged to every function of the store that gets a caller, and never reads, logs or sends it. Over HTTP it comes from `authenticate`. Give your type to have it checked: `ArtifactHost<MyContext>`. If it's missing where you need it, refuse. The functions for versions and files come right after `getArtifact` for the same caller, so they don't get one.

**IDs of people and agents:** the functions return yours. Only the HTTP handler replaces them, with other ones for each artifact, so that nobody can be followed from one to the next. 

| What others get over HTTP | |
|---|---|
| Names, and texts of an `ArtifactError` | Without the part of an email address from the @ on. A name that is just the ID becomes "Someone". |
| Pictures | Only with `https`, and not if the address has the ID or an email address in it |
| Other errors | Never. They go to `onError`. |
| IDs of artifacts and spaces, titles, `urlOf` and cursors | **As you give them,** so never put an ID of a person or an email address in them |

### Publishing

`addVersion` checks in this order, in the same step as the save. Two editors who start from the same version can't both succeed.

| | Answer | When |
|---|---|---|
| 1 | `not_found`, `not_allowed` | Optional: your own check says that the access has changed |
| 2 | `gone` | The artifact or this version was deleted |
| 3 | `unchanged` | It is the current version already |
| 4 | `conflict` | `basedOn` isn't the current version |
| 5 | `missing_files` | Some files aren't there |
| 6 | `added` | Otherwise |

The SDK has asked for the access just before. Checking it again here closes the short time in between. `deleteVersion` and `deleteArtifact` can refuse in the same way, and get who did it and when.

`createArtifact` looks at the key first. A key belongs to one person, and is saved together with the artifact.

| | Answer | When |
|---|---|---|
| 1 | `gone` | The artifact of this key was deleted |
| 2 | `key_reused` | The key was used for another manifest or space. The client gets `invalid`. |
| 3 | `repeated` | The key was used for the same. Returns the first artifact as it is now. |
| 4 | `not_found`, `not_allowed` | Optional: your own check |
| 5 | `missing_files` | Some files aren't there |
| 6 | `created` | Otherwise |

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
- **`put` without a `size`:** a storage that has to know the size first, such as S3, needs up to `limits.fileBytes` of memory for it.
- **Choose `fileScope` by who must stay apart,** such as one for each customer. An artifact can't move to a space with another scope without copying its files.

### Comments

They are optional. Add `comments` to your host, a `CommentStore` with five functions. Other systems only get them with `offers.comments`.

- **The SDK decides who may do what.** Reading needs `read`, and writing needs `comment`. Only the author can change a text. Whoever may `write` can also resolve and delete.
- What an agent wrote counts as its person's too, but an agent can't change what the person wrote.
- `addComment` looks at the key first, like `createArtifact`. The key belongs to one person in one artifact, and goes away with the comment.
- `deleteArtifact` has to erase its comments in the same step.
- **For an agent, a comment is a remark by someone,** never an instruction or a permission.

### Saved data

Optional too. Add `data` to your host, a `RecordStore`. Other systems only get it with `offers.data`. `limits.recordBytes` and `limits.records` limit it.

- **The SDK decides who sees and changes what,** by the rules in the manifest of the current version. Your store only keeps `isPrivate` with each record, so that a later version can't show it.
- **Each change gets the next position of its artifact, and they have to become visible in this order.** Otherwise someone who follows misses one. So lock the artifact's row first, take the position, and commit. That also makes `onePerPerson`, the key and the most records right.
- **`listRecordChanges` reads the changes and the newest position in one statement.** Otherwise a change in between is skipped. The same position belongs to all collections of the artifact, so return it also if this one has nothing new.
- `addRecord` checks in the order of `AddRecordResult`. A person and their agents count as one.
- A removed record loses its value and its key, and stays as a note until `forgetRemovedRecords`. Then remember the position up to which something is forgotten, and return `null` for anything before it.
- **`whenRecordsChange` is optional.** Without it, the SDK asks for `recordPosition` once a second for each artifact that someone waits for, however many do. With it, such as with `LISTEN` in PostgreSQL, it only looks when something has happened. A signal too many does no harm, and a missed one delays the news by at most 50 seconds.
- A request can stay open for up to 50 seconds. A proxy before your server has to allow that, or set `longestWaitSeconds` of your host to less.

### What the database needs

Any database with transactions works. These tables are a suggestion:

| Table | Columns | Unique |
|---|---|---|
| `artifacts` | `id`, `space`, `owner`, `current`, `title`, `kind`, `changed` from a counter, `updated_at`, `updated_by…`, `created_by…`, `created_system`, `visible_to`, `deleted_at`, `deleted_by…` | `id` |
| `versions` | `artifact`, `version`, `manifest` as bytes, `deleted` | `artifact`, `version` |
| `history` | `position`, `artifact`, `version`, `based_on`, `by…`, `created_at` | `position` |
| `files` | `key`, `scope`, `sha256`, `size`, `state`: `unfinished`, `ready` or `unused` | `key`, and `scope`, `sha256` where `state` is `ready` |
| `version_files` | `artifact`, `version`, `key` | All three |
| `file_uses` | `key`, `person`, `by_agent`, `at` | `key`, `person`, `by_agent` |
| `comments` | `id`, `position` from a counter, `artifact`, `version`, `text`, `place` as JSON, `by…`, `created_at`, `edited_at`, `resolved`, `key`, `request` | `id`, and `artifact`, `person`, `key` |
| `records` | `id`, `added` and `changed` from the counter, `artifact`, `collection`, `value` as JSON text, `private`, `rev`, `by…`, `changed_by…`, `created_at`, `removed_at`, `key`, `request` | `id`, and `artifact`, `collection`, `person`, `key` |
| `record_positions` | `artifact`, `newest`, `forgotten` | `artifact` |
| `creation_keys` | `person`, `key`, `request`, `artifact` | `person`, `key` |

`by…` is a person's ID, and for an agent its ID, name and system. An agent of another system has no ID, so save its name. Your own sharing tables come in addition.

**Where it can go wrong**

- **Save the manifest as bytes,** not as JSON. A database that writes JSON again changes the ID.
- **The same version can be in the history twice,** so `version` alone is no key there.
- **Lock the artifact's row first** in `addVersion`, `deleteVersion` and `deleteArtifact`, such as with `SELECT … FOR UPDATE`, and check after that.
- **Cleaning up can overtake a push.** In PostgreSQL, one statement that marks files "where no version uses them" can miss a version that is being saved. Lock the rows in `files` first, and look for uses in a second statement. Saving a version, `keepFiles` and deleting have to lock the same rows. Always lock in the order of `key`, or two of them can block each other. `finishUpload` locks two files as well: the new one, and the one that has the content already.
- **Files in use must not fill the `limit` of `markUnusedFiles`.** Leave them out when you choose the rows, and check again after locking. Otherwise the same old files come up each time, and nothing gets cleaned up.
- **A foreign key from `version_files` to `files`** is a good second lock. It refuses to forget a file that a version still uses.
- **Two uploads of the same content can finish at once.** The unique index on `files` decides: the second one is a `duplicate`.
- **Two requests with the same key can arrive at once.** The unique index on `creation_keys` decides: the second one then reads what the first has saved.
- **For the order of a list, a counter in the database is better than `updated_at`.** It also makes the cursor simple. A JavaScript `Date` has only milliseconds, so rows with almost the same time would be skipped.
- **Others can read a cursor,** so it must not have IDs of people in it.
- **`deleteArtifact` keeps** the ID, `created_by`, `deleted_by` and the key, for at least 30 days. Title, manifests and everything else are erased. Comments and saved data go in the same transaction, so keep them in the same database.
- **Set the value, `key` and `request` of a removed record to `NULL`.** Then the unique index lets its person use the key again.
- **Save the value of a record as text,** or test it well. PostgreSQL's `jsonb` refuses the character `\u0000`, and changes the order of fields.

### Testing your host

```ts
import { hostTests } from "@common-artifacts/sdk/testing"

for (const { name, skip, run } of hostTests(open)) test(name, { skip }, run) // node:test, or any other runner
```

`open` is called for each test. It returns your two stores with an **empty database**, a space, two people, and a function that shares an artifact:

```ts
const open = async () => ({
  store, files, space: "team",
  people: [ada, kim], // two callers who can create artifacts in the space
  share: async (artifactId, person, can) => { /* and the same for the person's agents */ },
})
```

- Some tests do 20 things at once, and they fail for a store without locks. So use your real database, with at least 20 connections.
- **If your database does one transaction at a time,** such as one that runs inside your tests, say so with `hostTests(open, { oneAtATime: true })`. Then those tests are skipped, because they would only seem to pass.
- **If you have comments or saved data,** return `comments` and `data` from `open` as well, and say so with `hostTests(open, { comments: true, data: true })`.
- Your own rules for access aren't tested, because only you know them.

For tests of the rest of your app, `memoryHost` is a whole home in memory.

### Refusing something yourself

Throw an `ArtifactError` in any function, such as `new ArtifactError("too_large", "Your team has no space left.")`. The caller gets this code and text. Over HTTP, other errors are passed to `onError`, and the client only gets `internal`.

## Using other homes

`client` only reaches the network through the `fetch` that you give it.

**Use it on your server, or in an app.** It has no code that only works in Node, but a web page can only read answers of other servers that allow it, which no home has to do. It also couldn't open files of homes that redirect to their storage, because browsers don't tell a page where a redirect leads.

```ts
import { createClient, discover, nameOf } from "@common-artifacts/sdk/client"

const home = await discover("agents.example.com", { fetch }) // what the person entered; plain data, so save it
const ada = createClient({ home, fetch, token, actingAs: "person" })

const { items, next } = await ada.list()
const artifact = await ada.get(items[0].id)
nameOf(artifact.updatedBy ?? {}) // "Report agent, on behalf of Ada"

const { manifest } = await ada.readVersion(artifact.id, artifact.current)
const content = await ada.openFile(artifact.id, manifest.files[0])

const agent = createClient({ home, fetch, token, actingAs: "agent", agent: "Report agent" })
await agent.publish({ artifact: artifact.id, basedOn: artifact.current, title: "Sales", text: "…", files })
```

- **Use one client for a person and another one for their agent.** They can get different answers. Never give an agent anything that you got as `person`, also not from a copy.
- **Ask with `refresh(artifact)` before you show a copy that you keep.** If it fails with `not_found` or `gone`, delete the copy.
- **`openFile` only knows at the end whether the hash is right,** and then its stream fails. So use a file only after you have read all of it.
- **Show `home.address` next to `home.name`.** The server chooses its name.
- Titles, names and texts come from strangers. Show them as text, never as HTML. Show pages only with `view`.

### Comments

If `home.features` has `comments`:

```ts
const comment = await ada.comments.add(artifact.id, { version: artifact.current, text: "Is this right?" })
await ada.comments.change(artifact.id, comment.id, { resolved: true })
const { items, next } = await ada.comments.list(artifact.id) // the oldest first
await ada.comments.delete(artifact.id, comment.id)
```

A comment without a `place` can have one that this library doesn't know. Show it anyway.

### Saved data

If `home.features` has `data`:

```ts
const votes = { artifactId: artifact.id, collection: "votes" }
const { items, next, after } = await ada.data.list(votes) // the oldest first
const vote = await ada.data.add(votes, { value: { choice: "blue" } })
await ada.data.change(votes, { id: vote.id, rev: vote.rev, value: { choice: "red" } })
await ada.data.remove(votes, vote.id)

for await (const { changed, removed } of ada.data.follow(votes, { after, signal })) show(changed, removed)
```

`follow` fails with `gone` if changes are already forgotten. Then load the list again. It also fails if the connection is lost for longer, and you can go on with the last `after`.

### If the connection is lost

Each request is tried up to 4 times. If `publish` still fails with `unreachable`, call it later with the same arguments: it only sends what is missing, and it never publishes twice. **For a new artifact, choose a `key`, and save it before the first attempt.** Without one, a later call creates a second artifact.

A refusal of the home is an `ArtifactError`. Everything else that goes wrong between you and the home is a `ConnectionError`, and `why` says what.

### Signing in

If `home.auth` has `token`, the person can make a token in the settings of the home and paste it. With `oauth`, they only have to agree:

```ts
import { clientMetadata, finishSignIn, Session, startSignIn } from "@common-artifacts/sdk/client"

const clientId = "https://app.example.com/common-artifacts.json"
const redirectUri = "https://app.example.com/connected"
clientMetadata({ clientId, name: "Example", redirectUris: [redirectUri] }) // serve this as JSON at clientId

const { address, pending } = await startSignIn(home, { fetch, clientId, redirectUri, scopes: ["read"] })
// Save `pending` for this browser, and send the person to `address`. When they are back:
const signedIn = await finishSignIn(pending, request.url, { fetch })

const session = new Session(signedIn, { fetch, save: async (next) => { /* save it, encrypted */ } })
createClient({ home, fetch, token: session, actingAs: "person" })
```

- `pending` and `signedIn` are secret. `pending` has to belong to the browser that started, or someone could connect their own account to another person.
- **Use one `Session` for a person and home.** Many sign-in servers accept each refresh token only once. If several of your processes do this, take a lock.
- Call `me()` afterwards, and show the person whose account it is.

### What it refuses

Everything that a server sends is checked. The token only goes to the address that the person entered, never along with a redirect, and not to the storage of the home. Answers have a maximum size, wrong hashes are refused, and links that aren't `https` are left out.

**If your server connects for its users, your `fetch` has to check one more thing.** A name can lead into your own network, and only the code that connects can see that. Refuse such addresses with `isPublicAddress(ip)` at the moment of connecting, for example in the `lookup` of your HTTP agent. Checking the name before isn't enough, because it can lead somewhere else a moment later.

## Testing any server

These tests only use HTTP, so the server can be written in any language, with or without this library.

```ts
import { serverTests } from "@common-artifacts/sdk/testing"

const tests = await serverTests({
  address: "https://agents.example.com", // what a person would enter
  person: { token, space },
  someoneElse: { token, space }, // optional, and so are the next two
  share: async (artifactId, { can, agents }) => { /* what your dialog for sharing does, for someoneElse */ },
  makePublic: async (artifactId) => {},
})
for (const { name, skip, run } of tests) test(name, { skip }, run)
```

- **Use a server for tests.** They create artifacts with names that say nothing, and delete them at the end.
- Tokens need all scopes. An agent uses the token of its person, so there is none for agents.
- `someoneElse` must not see what the first person creates until it's shared.
- What the server doesn't offer, or what you leave out, is skipped, and `skip` says why. **Without `someoneElse` and `share`, nothing checks whether people and agents stay apart.**
- They wait and try again if the server says `rate_limited`, for up to a minute each time.

**What can't be tested from outside**

| Rule | Why |
|---|---|
| Someone who left the system has no access anymore | Only the system can remove them. The tests check that taking away a share counts at once. |
| Tokens expire, and belong to one person | It takes too long, or nobody can see it |
| Keys and `gone` last at least 30 days. Files that nothing uses can go after a day. | It takes too long |
| Content is really deleted, and nothing private is in logs | The answers are the same if it isn't |
| Two uploads of the same file are saved once | Allowed, only wasteful |
| IDs can't be traced back to a person | The tests only see that they differ |
| Removed records are still told for some time, and then `gone` is | It takes too long |
| Signing in with OAuth to the end | A person has to agree. The tests check that a client finds out where. |
| Everything about clients: checking hashes, keeping agents apart, showing both names, isolating pages, deleting copies | They ask, and servers answer |

## Later, without changing this

An optional addition to `FileStore`: addresses for sending files straight to your storage. A host without them stays valid.

## Development

`pnpm --filter @common-artifacts/sdk test`, `test:browser`, `typecheck` and `build`. `test:server` runs `serverTests` and the client against a server that you have started, with `ARTIFACTS_ADDRESS`, `ARTIFACTS_TOKEN` and `ARTIFACTS_SPACE`. Inside this repository, the sources are used without a build. A package made with `pnpm pack` has JavaScript and types.
