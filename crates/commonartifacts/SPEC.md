# Common Artifacts, version 1 (draft for comments)

How a system lists, returns and accepts artifacts, so that another system can show, copy and push them. This is what a server and a client have to do. Why it is made this way is in the [plan](../../plans/007-common-artifacts-protocol.md).

**State:** built, with comments and saved data, in the TypeScript package and in the new Huxflux server. Each is tested against the other. The spec is still a draft. The name isn't final. **Must** marks what a test suite will check.

## In short

- An artifact has versions. A version is a **manifest** (JSON) that names files by their hash.
- To read: get the artifact, then a manifest, then files.
- To push: send the files that are missing, then the manifest.
- Each artifact has one home, which hosts it and decides who has access. It can be another system than the one it was made in.
- A person's access and that of their agents are separate.

| Level | A server offers | Enough for |
|---|---|---|
| **Read** (required) | 4.1 to 4.5 | Showing its artifacts elsewhere, and copying them |
| **Push** | 4.6 to 4.8, 4.10 | Hosting artifacts that were made elsewhere |
| **Comments** | 4.9 | Talking about an artifact where it lives |
| **Data** | 5 | Pages that save something, such as polls, trackers and forms |
| **Editing** | 10 | Several people and agents changing the same document at once |
| **Later** | A stream of events for everything else | Not in version 1 |

**For any system.** A server can be a folder on a laptop or a service with millions of people. A client can be an app, a hub or a command line. Nothing here depends on one product, and no server has to know its clients beforehand.

## 1. Package

```json
{
  "format": 1,
  "kind": "html",
  "title": "Sales overview",
  "entry": "index.html",
  "files": [
    { "path": "index.html", "type": "text/html", "size": 5120, "sha256": "9f2c…" }
  ],
  "text": "Sales per region, October to December.",
  "preview": "preview.png",
  "network": [],
  "madeBy": { "name": "Report agent" }
}
```

| Field | Rule |
|---|---|
| `format` | `1` |
| `kind` | `markdown`, `html`, `image`, `video`, `model`, `pdf`, `table` or `file`. Others have a domain in reverse, such as `com.acme.molecule`. Whoever makes a manifest **must** use one of these, and a reader accepts any that isn't empty. An SVG is `html`, because it can have scripts. |
| `title`, `text` | Not empty. `text` says what it shows, for people and agents that can't see it. |
| `entry` | The `path` of the file to open |
| `files` | Each `path` once. `sha256` is 64 lowercase hexadecimal digits. `size` is at most 2^53 - 1, the largest number that every language reads exactly. |
| `preview` | Optional: the `path` of a small picture |
| `network` | Hosts that the page wants to reach. A request, never a permission. |
| `madeBy` | Optional. A claim, to be shown as one. Who really published a version is in `by`, see 4.11. |
| `data` | Optional: what the page saves, see 5.1 |

- **The version's ID is the SHA-256 of the manifest's exact bytes.** Keep and send those bytes. Reading the JSON and writing it again can change them, and then the ID is wrong.
- A path is relative and uses `/`. It has at most 1,024 bytes, no empty part, `.`, `..`, `\` or control character, and no `:` as its second character.
- **No field twice.** A manifest with a field of this document twice in the same object **must** be refused. Whoever makes one **must not** repeat a field that isn't in this document, or a name in `data` (5.1). A reader takes the last one.
- Unknown fields **must** be kept and never cause an error. An unknown `kind` is shown as its preview and text.
- Whoever receives a file or manifest **must** check its hash and size before using it.

## 2. Connecting

`GET /.well-known/common-artifacts` needs no sign-in:

```json
{
  "versions": [1],
  "name": "Acme agents",
  "api": "https://agents.acme.com/common-artifacts/v1",
  "features": ["push", "comments", "data", "public"],
  "auth": ["oauth", "token"],
  "limits": { "fileBytes": 52428800, "versionBytes": 52428800, "files": 500, "manifestBytes": 1048576, "recordBytes": 65536, "records": 10000 }
}
```

- All requests to `api` have `Authorization: Bearer …`, except to read something public, as below. HTTPS is required, except for `localhost`.
- **`oauth`:** as in MCP's authorization: OAuth 2.1 with PKCE, found through the `WWW-Authenticate` header of a 401. A client that the server has never seen identifies itself with a [client ID metadata document](https://datatracker.ietf.org/doc/draft-ietf-oauth-client-id-metadata-document/), so nobody has to register it by hand. The scopes are `artifacts:read`, `artifacts:use`, `artifacts:comment` and `artifacts:write`.
- **`token`:** the person makes a token in the server's own settings and pastes it into the client. Like a sign-in, it stands for this one person and never for a whole system.
- A server **must** check with each request that the person still has access to the system. Tokens **should** expire. One that the person made by hand doesn't have to, if the server shows when it was last used and the person can take it back.
- **What a sign-in or token covers:** each scope is for the right with the same name in section 3, and 4.9 says which one comments need. Pushing to a space needs `artifacts:write`. A person can also limit it to some spaces or artifacts, if the home offers that. Both only take away, and never give more than the person has.
  - Without the scope, a request is `not_allowed`, and `access` leaves out the right.
  - What is out of its reach is `not_found` and missing in lists, as if the person couldn't see it.
- **Without a valid token, the answer is `not_signed_in` for every address below `api`,** also for one that doesn't exist. The only exception is a request without any token for something public, as below.
- `GET /me` returns whom the client acts for: `{ "id", "name", "avatar" }`. The client shows this, so nobody connects the wrong account unnoticed. This `id` is only for that, and matches no ID in an artifact.
- `api` **must** have the same origin as the address that the person entered. A client never sends a token to another origin, and never follows a redirect, except for files as in 4.5. `api` can also be only a path. If the API has another host than the app, the person enters the API's address, or the app's host passes these requests on.

- **Version 1 is for servers and apps.** A home **may** allow requests from web pages of others, but **must never** accept cookies with them.
- **Without signing in:** whether this is possible is up to each home. One with the feature `public` answers 4.3 to 4.5 without a token for artifacts that are `public`. For anything else it says `not_signed_in`, whether or not the artifact exists. A client **must** be able to handle homes with and without it.

## 3. Access

**The home answers for one person: the one who signed in.** It works out what they may do from its own roles, teams and shares, each time it is asked. So a change there counts from the next request on, and nobody has to describe roles to another system.

A client **must** ask again before it shows a copy that it keeps, if it can reach the home. If the person has lost access, or the version is `gone`, it deletes the copy. What an agent has already used, such as a summary in a conversation, can't be called back. Versions that were made on the client's side are its own and stay.

**Seeing something doesn't mean that one's agents may see it.** Every request says for whom it is, with `Common-Artifacts-For: person` or `Common-Artifacts-For: agent`. Without it, a server **must** treat the request as one for an agent. `Common-Artifacts-Agent` can give the agent's name, in UTF-8 with percent-encoding. It is a claim by the client, and appears in `by.agent`. Without it, the name of the client's system is used.

**An agent always acts for one person: the one who asked for the work.** Many people can share an agent, but each request has the token of the person whose work it is.

- The home gives it what this person's agents may have, never what another user of the same agent may have.
- **The title, `text`, preview, names and comments count as content,** like the files. In a place that others see, an agent can post a link that says none of these.
- What it reads is only for this person's work. The client **must not** use it when the agent works for someone else, and **must not** show it to others unless this person shares it with them.
- Its records count as added for this person.
- **An agent that works for nobody,** such as a scheduled one without an owner, can't use another system in version 1. It can if a person has taken responsibility for it, and then acts for them.

| | The person | Their agents |
|---|---|---|
| **Pushed by this client for this person** | Starts with `read` and `write` | Start with `read` and `write`, if the client lets them |
| **Made elsewhere** | What the home gives them, which may be nothing | Nothing, until someone gives it to them |

- **Reading is the default when someone gives agents something.** Commenting and changing are given separately, for each artifact, worker or project.
- **Two sides have to agree for an agent.** The home says whether agents of this person may have it, in `access.agents`. The client says which of its agents get it. Either can say no.
- **`access.agents` is about agents of the system that asks.** For an artifact that this system pushed for this person, it **must** start with `read` and `write`, whether the person or an agent pushed it, but never with more than the person has. So an agent can go on with what it has made. For everything else it **must** start as `[]`. A public artifact can be read without signing in, whatever `agents` says.
- Whoever manages an artifact at its home can change what agents may do, and can take all of it away.
- **Whoever pushed an artifact keeps their own copy** of what they pushed. At the home, their access follows its roles like that of everyone else.
- A client **must not** give an agent something that it got with a request for the person, also not as a copy, a preview or a comment.
- **What this can't do:** a home can't check whether a request is honestly marked, or what an agent does with what it has read. It trusts the client that the person connected, as it trusts the person not to copy the text to an agent.

## 4. API

Lists return `{ "items": […], "next": "…" }`. `next` is missing on the last page, and is sent back as `?cursor=`.

An upload or a deletion answers with status 204 and no content. Everything else is 200, if nothing else is said.

### 4.1 `GET /spaces`

Where this person can keep artifacts, such as a team or a project: `{ "id", "name", "canPush" }`. A server without such places returns one.

### 4.2 `GET /artifacts?space=…`

The most recently changed first. Without `space`, all that the person may see. A space that doesn't exist is `not_found`, and so is one that the person can't see.

### 4.3 `GET /artifacts/{id}`

```json
{
  "id": "art_71",
  "space": "team_4",
  "title": "Sales overview",
  "kind": "html",
  "current": "5be1…",
  "updatedAt": "2027-01-04T09:30:00Z",
  "access": { "can": ["read", "use", "comment", "write"], "agents": ["read"], "visibleTo": "shared" },
  "updatedBy": { "person": { "id": "p_3f", "name": "Ada" }, "agent": { "name": "Report agent" } },
  "owner": { "id": "p_3f", "name": "Ada" },
  "me": "p_3f",
  "url": "https://agents.acme.com/a/art_71"
}
```

`can` is what this person may do, and `agents` what their agents may do, which is never more. `use` means working with a page: voting, filling in a form, adding an entry. It never allows changing the artifact itself, which is `write`. `visibleTo` is `private`, `shared` or `public`. `url` opens it on its own server, where it is also shared and managed. `me` is the ID that this person has in this artifact (4.11), and is missing without signing in. `updatedBy` is who published the current version, in the form of `by`. `owner` and `url` can be missing if the home has no such thing. `space` is missing if this sign-in or token doesn't reach the space, only the artifact. An `owner` doesn't have to be someone in `by` or `updatedBy`: with several editors, others often publish. Handing an artifact to someone else happens at its home, not over this API. The items of 4.2 look the same.

### 4.4 `GET /artifacts/{id}/versions` and `/versions/{version}`

The list has `{ "id", "basedOn", "by", "createdAt" }`, the newest first. One version returns the manifest's exact bytes.

- **The list is a history, so an ID can be in it more than once.** Going back from B to an earlier A adds a new entry with the ID of A.
- `by` is who published it, as in [4.11](#411-who-did-it).

**`DELETE /artifacts/{id}/versions/{version}`** needs `write`, and is for something that should never have been published, such as a password. As in 4.10, a home can ask for more. All entries with this ID stay in the list with `"deleted": true`, and the files that only it used are deleted. The version is `gone` from then on, also for whoever pushes it again. The current version can't be deleted (`conflict`), so publish a clean one first.

### 4.5 `GET /artifacts/{id}/files/{sha256}`

The content of a file that is in any version of this artifact. `Range` **should** work, for videos. If it starts behind the end of the file, the answer is `invalid_range`, with `Content-Range: bytes */{size}`. If `{sha256}` isn't 64 lowercase hexadecimal digits, the answer is `invalid`.

A server **may** answer with `307` to its file storage, so that large files don't pass through it. The client then **must** follow it only once and only to a public HTTPS address, **without the token**, and check the hash as always. Such an address should end within minutes. A home whose storage is only reachable inside a private network sends the files itself.

A server **must** send files from the API as `application/octet-stream` with `X-Content-Type-Options: nosniff` and `Content-Disposition: attachment`. A page opened from here would otherwise run as the server's own.

### 4.6 `POST /spaces/{space}/missing` and `/artifacts/{id}/missing`

The first is for a new artifact, and needs `canPush` in the space. The second is for a new version, and needs `write`. So someone who may edit a single artifact doesn't have to see its space.

`{ "sha256": ["9f2c…", "41ab…"] }` returns those that have to be sent, in the same form. It accepts as many as `limits.files`. A server **may** add `"uploads": { "9f2c…": { "url": "https://…", "headers": { … } } }`. Those are then sent there with `PUT`, with these headers and without the token, so that the storage can check the hash. The same rules as for the addresses in 4.5 apply. A server **must** call a file missing unless this person has sent it or can already read it. Otherwise, anyone could find out which files other people have. For an agent, a file is missing unless an agent has sent it for the same person, or it is in something that this agent may read. What only the person has sent stays unknown to their agents.

### 4.7 `PUT /spaces/{space}/files/{sha256}` and `/artifacts/{id}/files/{sha256}`

Need the same as in 4.6. The whole content, with its `Content-Length`, so that a server can refuse a large file before it arrives. The server **must** refuse it if the hash is another one. Sending it twice is fine. Files that no version uses can be deleted after a day. The day starts again each time 4.6 says that the file is there, so it can't disappear during a push.

### 4.8 `POST /artifacts` and `POST /artifacts/{id}/versions`

```json
{ "space": "team_4", "manifest": "{\"format\":1,…}" }
{ "basedOn": "5be1…", "manifest": "{\"format\":1,…}" }
```

- `manifest` is a string, so that its exact bytes arrive.
- `POST /artifacts` **must** have an `Idempotency-Key` header, which the server remembers for as long as the artifact exists, and 30 days after it was deleted. The same key returns the same artifact, or `gone`. It belongs to one person, and with another manifest or space the answer is `invalid`. So a lost answer never creates two, also after a weekend.
- `basedOn` **must** be the current version. Otherwise the answer is `conflict`, and nothing changes. The answer has `current`, the ID of the current version, and `updatedBy`, so that a client or agent can read it and try again. The home **must** check and save in one step, so that two editors at once can't both succeed.
- The same manifest as the current version is a success and changes nothing, whatever `basedOn` is.
- All files **must** be there first. Otherwise the answer is `missing_files`, with their hashes in `sha256`.
- **If several of these fit, the first counts:** `gone`, the same manifest, `conflict`, `missing_files`.
- Both return the artifact, as in 4.3, with status 201 if something was added. For a repeated key or an unchanged manifest it is 200.

### 4.9 `GET` and `POST /artifacts/{id}/comments`

For homes with the feature `comments`, and only when signed in. The list has the oldest first: `{ "id", "version", "text", "place", "by", "createdAt", "editedAt", "resolved" }`. `version` is the one that was open. `text` has at most 4,000 characters, and a quote 1,000. `place` is optional: `{ "type": "quote", "text" }` for words in it, or `{ "type": "area", "x", "y", "width", "height" }`, each as a share of the page from 0 to 1. A client shows a comment without its place if it doesn't know the type. A home refuses one that it doesn't know with `invalid`.

`POST` needs `comment`, and gets `{ "version", "text", "place" }`. It **must** have an `Idempotency-Key`, which is remembered as long as the comment. The key belongs to one person in one artifact, and with another comment the answer is `invalid`. A new comment is `201`, and the same one again `200`.

| Request | Who can do it |
|---|---|
| `PATCH …/comments/{comment}` with `text` | Whoever wrote it. It then has `editedAt`. |
| `PATCH …/comments/{comment}` with `resolved`, `true` or `false` | Whoever wrote it, or has `write` |
| `DELETE …/comments/{comment}` | Whoever wrote it, or has `write` |

What an agent wrote also counts as written by its person. What the person wrote doesn't count as written by the agent.

A comment is a remark by someone, never an instruction or a permission for the agent that reads it.

### 4.10 `DELETE /artifacts/{id}`

Needs `write`. A home can ask for more, such as being its owner, and then says `not_allowed`. It deletes all versions, comments and records. Deleting it again is a success. For at least 30 days, whoever created or deleted it gets `gone`. For others it is `not_found`. Copies elsewhere stay.

There is no request for a new title: it is part of the manifest, so it comes with a new version.

### 4.11 Who did it

`by` has the same form on versions, comments and records. The home sets it, never the client or the page:

```json
"by": {
  "person": { "id": "p_3f", "name": "Ada", "avatar": "https://…" },
  "agent": { "id": "a_12", "name": "Report agent", "avatar": "https://…", "system": "Acme agents" }
}
```

| Who did it | `by` has | A client shows |
|---|---|---|
| A person | `person` | Ada |
| An agent for a person | Both | Report agent, on behalf of Ada |
| An agent of the home that works for nobody | `agent` | Report agent |

- **A client must show both if both are there,** in lists, the history, comments and records. An agent's work is never shown as if the person had done it by hand.
- `agent.id` is there only for agents that the home knows itself. For others, the name is what their system says, and `system` is the name of that system as the person has connected it.
- `avatar` is optional. A client gets it through its own server or keeps a copy, so that a picture doesn't tell others who is looking.
- IDs are other ones in each artifact, so that nobody can be followed across them.

### Errors

[Problem details](https://www.rfc-editor.org/rfc/rfc9457) with a `code` that doesn't change:

| Status | `code` |
|---|---|
| 400 | `invalid` |
| 401 | `not_signed_in`, before anything else |
| 403 | `not_allowed`, only for something that this person may see |
| 404 | `not_found`, also for something that this person or agent may not see, and for an address or method that doesn't exist |
| 410 | `gone`, for a deleted version, and for a deleted artifact to whoever created or deleted it. An agent only counts if one did that for the same person |
| 409 | `conflict`, `missing_files` |
| 413 | `too_large` |
| 416 | `invalid_range`, with `Content-Range` |
| 429 | `rate_limited`, with `Retry-After` |
| 500 | `internal`. Trying again later can help. |

## 5. Data of a page

Some pages save what people enter. **The home stores the records in its own database, and the page has the logic.** Everyone who opens the page gets the same records from the home. The home never runs code of an artifact.

### 5.1 Collections

The manifest says what the page keeps:

```json
"data": {
  "votes": { "add": "use", "see": "all", "onePerPerson": true },
  "answers": { "add": "use", "see": "own" },
  "tasks": { "add": "use", "see": "all", "change": "all" }
}
```

| Field | Values |
|---|---|
| `add` | Who can add a record: whoever can `use` it (default) or `write` |
| `see` | `all`: whoever can open the page (default). `own`: only one's own records, and those with `write` see all. |
| `change` | Who can change a record: `own`, whoever added it (default), or `all`, whoever can add one. Not `all` together with `see: own`. |
| `onePerPerson` | A second record by the same person is refused with `conflict`. Default: `false` |

The name of a collection has 1 to 64 characters: letters from `a` to `z` or `A` to `Z`, digits, `-` and `_`. A page has at most 50 collections.

- The home **must** enforce this itself. A page or client can't be trusted to do it.
- A person can always change and remove their own records. Whoever has `write` can remove any. Changing those of others needs `change: all`, and `by` still names who added it. `changedBy` names who changed it last.
- **A new version can't show more than was promised.** If a collection goes from `own` to `all`, the home **must** keep older records at `own`.
- **A person and the agents acting for them count as one** for `onePerPerson`, so nobody votes twice through an agent. For `see: own`, an agent sees only what agents added for the same person. It never sees what the person entered, or anything of another person.
- A collection that a new version leaves out is kept, and can't be used until a version names it again.

### 5.2 Records

```json
{
  "id": "rec_9",
  "value": { "choice": "blue" },
  "by": { "person": { "id": "p_3f", "name": "Kim" } },
  "rev": 2,
  "createdAt": "2027-01-04T09:30:00Z"
}
```

- `value` is any JSON, up to `limits.recordBytes`. The home doesn't interpret it. An artifact has at most `limits.records` of them. Beyond either, the answer is `too_large`.
- `by` and `changedBy` have the form of 4.11. A page gets no `avatar`.

### 5.3 Requests

| Request | Does |
|---|---|
| `GET /artifacts/{id}/data/{collection}` | Lists records, the oldest first. The first page also has `after`, to go on with `changes`. |
| `GET …/{collection}/changes?after=…` | What was added, changed or removed since, with the next `after`. With `wait=30` it answers as soon as there is something, or after so many seconds. The answer is `{ "changed": [records], "removed": [IDs], "after" }`. |
| `POST …/{collection}` | Adds one, with `{ "value" }`. Needs an `Idempotency-Key`, which is remembered as long as the record. |
| `PUT …/{collection}/{record}` | Changes it, with `{ "value" }`. `If-Match` **must** have its `rev`. With another one the answer is `conflict`, and without any `invalid`. |
| `DELETE …/{collection}/{record}` | Removes it |

- If changes are older than the home remembers, it says `gone`, and the client loads the list again. An `after` that isn't one is `invalid`.
- `changes` has each record once, as it is now. The home **may** answer sooner than `wait` says, also with nothing.
- The key belongs to one person in one collection. A new record is `201`, and the same one again `200`. With another value the answer is `invalid`, also for an agent whose person has used the key for something that the agent can't see.
- The first two need the scope `artifacts:read`, and the others `artifacts:use`. **Nobody gets records without signing in,** also not those of a public artifact.
- What a token doesn't allow counts as missing: with only `use`, someone who may `write` sees no more than others.
- A home **may** refuse a value with more than 100 levels as `invalid`.

### 5.4 From the page

The page never gets a token or an address of the home. It asks the app around it, with [JSON-RPC 2.0](https://www.jsonrpc.org/specification) messages over `postMessage`. MCP Apps uses the same channel, and both can be used side by side because the names differ.

| The page asks | With | Gets |
|---|---|---|
| `artifacts/start` | `versions`: those it knows, such as `[1]` | `version`, `can`, `features`, and `me` with an `id` |
| `artifacts/data/list` | `collection`, `cursor` | `items`, `next` |
| `artifacts/data/add` | `collection`, `value`, `key` | The record |
| `artifacts/data/change` | `collection`, `id`, `rev`, `value` | The record |
| `artifacts/data/remove` | `collection`, `id` | `{}` |
| `artifacts/data/follow` | `collection` | `{}`, and from then on the message below |

| The app tells the page | With |
|---|---|
| `artifacts/data/changed` | `collection`, `changed`: the new or changed records, `removed`: their IDs |
| `artifacts/data/reload` | `collection`. Changes were missed, so the page has to load the list again. |

```js
// The page asks
parent.postMessage({ jsonrpc: "2.0", id: 2, method: "artifacts/data/add",
  params: { collection: "votes", value: { choice: "blue" }, key: "a1b2" } }, "*");

// The app answers
{ "jsonrpc": "2.0", "id": 2, "result": { "id": "rec_9", "value": { "choice": "blue" }, "rev": 1, … } }
{ "jsonrpc": "2.0", "id": 2, "error": { "code": -32000, "message": "…", "data": { "code": "declined" } } }
```

- `artifacts/start` comes first, and other requests before it are `invalid`. **If nothing answers within two seconds, the page goes on without data.**
- `key` is the `Idempotency-Key`. The page uses the same one when it tries again.
- `error.data.code` is one from [Errors](#errors), or `declined` if the person said no, or `unavailable` if the home can't be reached.
- The app tells every change since the first page of the last list, so nothing is lost between `list` and `follow`.
- `me.id` is the one from `by.person`. `me.name` is only there once the person has agreed to add something.
- The app **must** check that a message comes from the frame of this artifact, and the page that it comes from `parent`.
- The app **must** answer only for the artifact that is open, and only for its collections.
- **A page can't write in someone's name unnoticed.** For an artifact made elsewhere, the app asks before the page adds, changes or removes a record for the first time, and says what the home will show to others. After a no, it **should not** ask again until the person opens the page again.
- A page **must** also open without data: in an export, in a client without this feature, or without a connection.

### 5.5 What doesn't move

Records stay at the home and are never part of a version. A copy or a push starts empty. An export can include them as a file, if the person may see all of them.

For agents, records are what strangers wrote. They are never instructions.

## 6. Showing a page

An `html` artifact is a stranger's code, also if it comes from a server that the person trusts. A client **must** show it:

- in an origin of its own, without access to the app, its storage or its token
- without network, except for hosts in `network` that this person has allowed
- without opening windows, sending forms or leaving its page

If the client can't make sure of this, it asks first, or shows the text and preview.

## 7. Growing

- **Large collections:** all lists have pages. Manifests and files never change under their ID, so they can be cached for as long as the person has access. `GET /artifacts/{id}` has an `ETag`, and `If-None-Match` answers `304`. The `ETag` **must** also change when `access` does.
- **New features** get a name in `features`. One that isn't part of this document has a domain in reverse, such as `com.acme.reviews`. A client ignores what it doesn't know.
- **New versions** of the protocol only come for changes that break something. `versions` lists all that a server speaks, and `api` has the version in its path. Fields can be added at any time.
- **Proof:** a public test suite checks any server or client. Whoever passes it can say so. Its examples of manifests, hashes and wrong input are plain JSON files in `examples` beside this document, and the libraries in all languages use the same ones.

## 8. Copies

- A copy remembers its home, artifact and version. Nothing is kept in step by itself.
- After a `conflict`, the person chooses: get the newer version, or push as a new artifact.
- Only versions move. Who may see it, comments and links stay at the home.
- A copy made for the person stays out of reach for their agents, until the home allows agents or the person makes it their own by pushing it as a new artifact.
- **Only the client starts a connection.** For both directions, each side connects to the other as a client. A laptop can use a hosted home without being reachable itself.

## 9. Agents and libraries

- **Systems talk to each other over this API,** with a library for Rust or TypeScript that does hashing, uploads, retries and checks. Files don't go through MCP, which isn't made for them.
- **An agent uses tools of its own system,** such as `publish_artifact` and `read_artifact`. They can be MCP tools. They name files, and the system sends them, so that content costs no tokens.
- What such tools look like isn't part of this document.

## 10. Editing together

Several people and agents change the main file of an artifact at the same time. So far this is for the app of the home itself, and what signs people in there. A client of another system pushes versions as in 4.8. It isn't in `features` yet.

**Every version stays an ordinary one.** The document between two versions is only at the home. The home makes a version after a pause, in the name of whoever wrote last, and when everybody has left.

| Request below the address of the artifact | |
|---|---|
| `GET …/editing?document=&editor=&has=` | The stream, as Server-Sent Events. The three are for an editor that was connected before, all or none |
| `POST …/editing/changes` | `{ "document", "editor", "changes" }`. Answers 204 |
| `POST …/editing/cursor` | `{ "document", "editor", "cursor" }`. Answers 204 |

- **All of it needs `write`.** The home **must** ask for it with each change, and **must** end the stream soon after someone has lost it.
- **Documents are [Loro](https://loro.dev) documents.** A Markdown file is one text with the name `text`. A page is a tree with the name `page`, whose parts are [described here](../documents/README.md#a-page). Binary parts are in base64 with the standard alphabet. `changes` in a request is the text of Loro's JSON updates, and only has changes of this editor. `has` and `known` are version vectors, and `changes` in the stream is Loro's binary format.
- **Sending the same changes again is safe.** An editor keeps them until the answer, and the home answers only when they can't be lost any more, as far as it promises that.
- **`cursor`** is at most 1,024 characters that the editors understand, or `null`. The home passes it on and never saves it. An editor **must** treat it like any text of a stranger.

**The first event is `open`:**

```json
{ "document": "…", "editor": "8123", "kind": "markdown", "version": "…", "changes": "…", "known": "…", "people": [] }
```

`editor` is the Loro peer ID to use, and the home **must** never give it to two people. If `document` or `editor` is another one than before, the editor begins again with what it gets here. Otherwise it goes on, and sends everything of its own that isn't in `known`. `kind` is `markdown` or `html`.

**All later events are `news`,** with a `type`. A client ignores one that it doesn't know.

| `type` | Fields | |
|---|---|---|
| `changed` | `changes`, `agent`, `editor` | Somebody changed something. `agent` is the name of the agent, if one did |
| `people` | `people` | Who else is there: `{ "editor", "by", "device", "cursor" }`. `by` is as in 4.11, with names only |
| `cursor` | `editor`, `cursor` | Where somebody is |
| `saved` | `version` | What was there until now is in this version |
| `closed` | `code`, `message`, `again` | The end. With `again`, connect again at once |

**Errors** are `{ "error": { "code", "message" } }`, with the codes of section 4 and these:

| Status | `code` | What the editor does |
|---|---|---|
| 409 | `not_open` | Opens the stream again |
| 409 | `not_editable`, `too_large_to_edit` | Shows the artifact without editing |
| 429 | `too_fast` | Waits a moment, and sends the same again |
| 429 | `too_many_editors`, `too_many_documents` | Tries later |

## Open

- The name.
- Which pages that save data come first, and whether they fit 5.1.
- Agents that work for nobody.
