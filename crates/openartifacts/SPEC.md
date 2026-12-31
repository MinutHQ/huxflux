# Open Artifacts, version 1 (draft for comments)

How a system lists, returns and accepts artifacts, so that another system can show, copy and push them. This is what a server and a client have to do. Why it is made this way is in the [plan](../../plans/007-open-artifacts-protocol.md).

**State:** only the [package](#1-package) is built. The name isn't final. **Must** marks what a test suite will check.

## In short

- An artifact has versions. A version is a **manifest** (JSON) that names files by their hash.
- To read: get the artifact, then a manifest, then files.
- To push: send the files that are missing, then the manifest.
- Each artifact has one home. The home decides who may see it.

| Level | A server offers | Enough for |
|---|---|---|
| **Read** (required) | 3.1 to 3.5 | Showing its artifacts elsewhere, and copying them |
| **Push** | 3.6 to 3.8 | Receiving artifacts |
| **Later** | Comments, events, shared data | Not in version 1 |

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
| `kind` | `markdown`, `html`, `image`, `video`, `model`, `pdf`, `table` or `file`. Others have a domain in reverse, such as `com.acme.molecule`. |
| `title`, `text` | Not empty. `text` says what it shows, for people and agents that can't see it. |
| `entry` | The `path` of the file to open |
| `files` | Each `path` once. `sha256` is 64 lowercase hexadecimal digits. |
| `preview` | Optional: the `path` of a small picture |
| `network` | Hosts that the page wants to reach. A request, never a permission. |
| `madeBy` | Optional. A claim, to be shown as one. |

- **The version's ID is the SHA-256 of the manifest's exact bytes.** Keep and send those bytes. Reading the JSON and writing it again can change them, and then the ID is wrong.
- A path is relative and uses `/`. It has at most 1,024 bytes, no empty part, `.`, `..`, `\\` or control character, and no `:` as its second character.
- Unknown fields **must** be kept and never cause an error. An unknown `kind` is shown as its preview and text.
- Whoever receives a file or manifest **must** check its hash and size before using it.

## 2. Connecting

`GET /.well-known/open-artifacts` needs no sign-in:

```json
{
  "versions": [1],
  "name": "Acme agents",
  "api": "https://agents.acme.com/open-artifacts/v1",
  "features": ["push"],
  "auth": ["oauth", "token"],
  "limits": { "fileBytes": 52428800, "versionBytes": 52428800, "files": 500 }
}
```

- All requests to `api` have `Authorization: Bearer …`. HTTPS is required, except for `localhost`.
- **`oauth`:** as in MCP's authorization: OAuth 2.1 with PKCE, found through the `WWW-Authenticate` header of a 401. The scopes are `artifacts:read` and `artifacts:write`.
- **`token`:** the person makes a token in the server's own settings and pastes it into the client.
- `api` **must** have the same origin as the address that the person entered. A client never sends a token to another origin, and never follows a redirect there.

## 3. API

Lists return `{ "items": […], "next": "…" }`. `next` is missing on the last page, and is sent back as `?cursor=`.

### 3.1 `GET /spaces`

Where this person can keep artifacts, such as a team or a project: `{ "id", "name", "canPush" }`. A server without such places returns one.

### 3.2 `GET /artifacts?space=…`

The most recently changed first. Without `space`, all that the person may see.

### 3.3 `GET /artifacts/{id}`

```json
{
  "id": "art_71",
  "space": "team_4",
  "title": "Sales overview",
  "kind": "html",
  "current": "5be1…",
  "updatedAt": "2027-01-04T09:30:00Z",
  "access": { "can": ["read", "write"], "visibleTo": "shared" },
  "url": "https://agents.acme.com/a/art_71"
}
```

`visibleTo` is `private`, `shared` or `public`. `url` opens it on its own server, where it is also shared and managed. The items of 3.2 look the same.

### 3.4 `GET /artifacts/{id}/versions` and `/versions/{version}`

The list has `{ "id", "basedOn", "createdAt" }`, the newest first. One version returns the manifest's exact bytes.

### 3.5 `GET /artifacts/{id}/files/{sha256}`

The content of a file that is in any version of this artifact. `Range` **should** work, for videos.

A server **must** send files from the API as `application/octet-stream` with `X-Content-Type-Options: nosniff` and `Content-Disposition: attachment`. A page opened from here would otherwise run as the server's own.

### 3.6 `POST /spaces/{space}/missing`

`{ "sha256": ["9f2c…", "41ab…"] }` returns those that have to be sent, in the same form. A server **must** call a file missing unless this person has sent it or can already read it. Otherwise, anyone could find out which files other people have.

### 3.7 `PUT /spaces/{space}/files/{sha256}`

The whole content. The server **must** refuse it if the hash is another one. Sending it twice is fine. Files that no version uses can be deleted after a day.

### 3.8 `POST /artifacts` and `POST /artifacts/{id}/versions`

```json
{ "space": "team_4", "manifest": "{\"format\":1,…}" }
{ "basedOn": "5be1…", "manifest": "{\"format\":1,…}" }
```

- `manifest` is a string, so that its exact bytes arrive.
- `POST /artifacts` **must** have an `Idempotency-Key` header, which the server remembers for a day. The same key returns the same artifact, so a lost answer never creates two.
- `basedOn` **must** be the current version. Otherwise the answer is `conflict`, and nothing changes.
- The same manifest as the current version is a success and changes nothing, whatever `basedOn` is.
- All files **must** be there first. Otherwise the answer is `missing_files`, with their hashes in `sha256`.
- Both return the artifact, as in 3.3.

### Errors

[Problem details](https://www.rfc-editor.org/rfc/rfc9457) with a `code` that doesn't change:

| Status | `code` |
|---|---|
| 400 | `invalid` |
| 401 | `not_signed_in` |
| 403 | `not_allowed`, only for something that this person may see |
| 404 | `not_found`, also for something that this person may not see |
| 409 | `conflict`, `missing_files` |
| 413 | `too_large` |
| 429 | `rate_limited`, with `Retry-After` |

## 4. Showing a page

An `html` artifact is a stranger's code, also if it comes from a server that the person trusts. A client **must** show it:

- in an origin of its own, without access to the app, its storage or its token
- without network, except for hosts in `network` that this person has allowed
- without opening windows, sending forms or leaving its page

If the client can't make sure of this, it asks first, or shows the text and preview.

## 5. Copies

- A copy remembers its home, artifact and version. Nothing is kept in step by itself.
- After a `conflict`, the person chooses: get the newer version, or push as a new artifact.
- Only versions move. Who may see it, comments and links stay at the home.
- One side has to be reachable. A client on a laptop always starts the connection.

## Questions for whoever builds a server

1. Do spaces fit your teams and projects, or does a person need to see a tree?
2. Do you already sign other systems in with OAuth, as for MCP?
3. Are 50 MB for a version enough? If not, uploads have to continue after a lost connection, which version 1 leaves out.
4. Should your agents push by themselves, or only when a person says so?
