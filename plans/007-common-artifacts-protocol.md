# Common Artifacts protocol

**Working name.** "Common Artifacts" is already used by several projects, so the name must change before anything is published. See [Before we publish](#before-we-publish).

An open protocol for artifacts made by agents: how one is described, shown, stored, and moved between systems. **Any server and any client can use it,** from a folder on a laptop to a service for millions of people. Huxflux and the general agent system are only the first two. A rule that is there for just one of them doesn't belong in it.

```
          Huxflux                                      General agent system
  one user, on their machine                         many teams, hosted
 ┌───────────────────────────┐    connect, push     ┌───────────────────────────┐
 │ agents make artifacts     │ ───────────────────▶ │ agents make artifacts     │
 │ shows its own and theirs  │ ◀─────────────────── │ shares them with people   │
 └───────────────────────────┘    list, show, pull  └───────────────────────────┘
       server and client                                  server and client
```

**The exact rules of version 1 are in the [draft](../crates/commonartifacts/SPEC.md).** Where they differ from the overview of the API below, the draft counts.

## Principles

1. **Neutral.** Nothing in it mentions Huxflux, agents' turns or projects.
2. **Small core, optional features.** A server that only lists and returns artifacts already conforms.
3. **What is open is who hosts an artifact, and who has access.** The content is just files. The server that hosts it decides about sharing, and the protocol doesn't define teams or roles.
4. **A person's access isn't that of their agents.** See [below](#who-has-access).
5. **Reuse standards:** HTTP, JSON, SHA-256, OAuth as MCP uses it, and MCP Apps for messages from a page.
6. **An artifact still opens without its server.** It is a folder of files with a description.

## The parts

| Part | Defines | Required |
|---|---|---|
| **Package** | The files and description of one version | Yes |
| **Server API** | List, read, push, comment, follow changes | Reading: yes. The rest: optional. |
| **Page** | How a page is isolated and talks to the app around it | For clients that show pages |

## Package

A version is a set of files and one manifest:

```json
{
  "format": 1,
  "kind": "html",
  "title": "Sales overview",
  "entry": "index.html",
  "files": [
    { "path": "index.html", "type": "text/html", "size": 5120, "sha256": "9f2c…" },
    { "path": "app.js", "type": "text/javascript", "size": 20480, "sha256": "41ab…" }
  ],
  "text": "Sales per region, October to December.",
  "preview": "preview.png",
  "network": [],
  "madeBy": { "name": "Report agent" }
}
```

- **A version's ID is the SHA-256 of its manifest's exact bytes.** The manifest holds the hash of every file, so the ID proves the whole content. The same version has the same ID on every server.
- Versions never change. A new one names the version it is based on when it is pushed.
- `text` is required, so agents, command-line clients and screen readers always get something. `preview` is optional.
- `network` lists hosts the page wants to reach. It is a request, not a permission.
- `madeBy` is a claim, and is shown as one.
- Paths are relative and never contain `..`. Unknown fields are kept, not refused.

### Kinds

Core kinds are `markdown`, `html`, `model`, `image`, `video`, `pdf`, `table` and `file`. Others have a domain name in reverse, such as `com.acme.molecule`.

**A custom kind can bring its own viewer** as files in the package. Another system can then show it without installing anything, in the same isolated frame as any page. A client that has a better viewer may use that. If neither exists, it shows `preview` and `text`.

## Server API

A server describes itself at `/.well-known/common-artifacts`: its name, address, protocol versions, limits, sign-in method and features.

```
Core
GET  /spaces                                 places this person can use
GET  /artifacts?space=…&cursor=…
GET  /artifacts/{id}                         title, current version, access, links
GET  /artifacts/{id}/versions
GET  /artifacts/{id}/versions/{version}      the manifest
GET  /artifacts/{id}/files/{sha256}

push
POST /uploads                                which of these hashes are missing?
PUT  /uploads/{sha256}                       in parts, can be continued
POST /artifacts                              create in a space
POST /artifacts/{id}/versions                manifest and the version it is based on

comments
GET  /artifacts/{id}/comments                and POST

events
GET  /events?after=…                         a stream, or ask now and then

DELETE /artifacts/{id}                       optional
```

- **A space** is wherever a server keeps artifacts: a team, a folder or a project. The protocol gives it only an ID and a name. This keeps multi-tenancy inside the server that has it.
- **`access`** says what this person can do (`read`, `comment`, `write`) and who can see it, as `private`, `shared` or `public`. A `manage_url` opens the server's own sharing page.
- **An artifact that a person may not see looks as if it doesn't exist.**
- **A push** sends only missing files. It is refused with `conflict` if the current version isn't the one it is based on. Sending the same push twice creates one version.
- **A server says a file is present only if this person already has access to it or has uploaded it.** Otherwise anyone could find out whether another team has a certain file.
- **Errors are standard:** `not_signed_in`, `not_allowed`, `not_found`, `conflict`, `invalid`, `too_large`, `rate_limited`, `unsupported`.

### Sign-in

OAuth 2.1 with PKCE, found the same way as in MCP authorization, with the scopes `read`, `comment` and `write`. An access token is for one server and is never sent to another.

## Between two servers

**Every artifact has one home.** Copies elsewhere remember where they came from. There is no automatic two-way sync, because that would need merging.

| Action | What happens |
|---|---|
| **Show** | The artifact stays at its home. The client reads it from there, and files may be kept locally by hash. |
| **Push** | Creates an artifact in a space on the other server, or adds a version to one pushed earlier |
| **Pull** | Makes a local copy that an agent can continue on |

- The pushing side remembers the link: which artifact there, and the last version it pushed. This is like a remote in Git.
- If the artifact also changed there, the push is refused. The person then chooses: pull their version, or push as a new artifact.
- Only versions move. Comments, access and live sessions stay where they are.
- **Only one side must be reachable.** Huxflux on a laptop always starts the connection.

## Who has access

| | The user | Agents in Huxflux |
|---|---|---|
| **Made in Huxflux, hosted here** | Yes | The one that made it, and those in its project |
| **Made in Huxflux, hosted elsewhere** | Yes | The same. Where it is hosted changes nothing |
| **Made elsewhere** | If that system lets them | No, unless they are given access |

- **Reading is the default.** The user can also let a worker or project comment and make changes.
- **An agent gets something made elsewhere** only if its home allows agents, and the user gives it to a worker or a project. The user can do this in a message, by adding the artifact to it.
- **The hub enforces this for its agents.** They never have the key for the other system. They ask the hub with the same tools as for local artifacts, and one they may not have looks as if it doesn't exist.
- **Huxflux keeps the versions that were made here** also when they are hosted elsewhere. They stay readable if the other system is away or the connection ends.
- **Comments made at the home** are shown to the user, and go to the agent when the user sends them, as with local ones.

## Page

- **Isolation:** the page gets an origin of its own and no network, except hosts that the person approved.
- **Messages:** MCP Apps, with a few additions for artifacts.
- A page that needs data from its home server asks the app. The app's server makes the call as the signed-in person. **The page and the client never see the token for the other server.**
- A page must open without any of these messages.

## Shared data in a page

Polls, trackers and forms with several users need stored records. **This is the feature `data` of version 1,** see the [draft](../crates/commonartifacts/SPEC.md#5-data-of-a-page). It is small on purpose: collections with a few rules, and no code on a server. The [Agent Artifact Protocol](https://github.com/deependras1110/agent-artifact-protocol) draft has a careful design for this part. Compare with it before building, and give credit for what we take.

Records always live at the artifact's home and are never part of a version.

## Artifacts and apps

| | Artifact | App |
|---|---|---|
| **What it is** | Files, with logic only in the page | Has a server of its own |
| **What it can keep** | Records at its home, by the rules of the protocol | Whatever its server does |
| **Examples** | A report, a prototype, a poll, a form, a tracker | Sends email, uses secret keys, calls other services, runs on a schedule |

**Apps are left out for now** and will be something of their own, not a kind of artifact. The protocol gets no feature that runs code on a server.

## With MCP and A2A

- **MCP:** a server can also offer artifacts as MCP tools and resources, so that agents need no special client.
- **A2A:** an A2A result can hold a reference to an artifact: server, ID and version. A general agent that asks Huxflux for work gets the result this way, and the reverse.

## How Huxflux uses it

- **Its own clients use this API for stored artifacts,** so it is tested every day and any Common Artifacts client can connect to Huxflux.
- The user connects another server once, in settings. Its artifacts then appear beside local ones, marked with where they live.
- All remote files are checked against their hash and shown in Huxflux's own isolated frame. A connected server is trusted to hold its artifacts, not to run code outside the frame.
- **Pushing is a policy action,** because content leaves the machine. The default is Ask, and the question shows the files and the destination. Making something public is only done by a person, on the other server.
- Which space a project pushes to can be set per project.
- If the other server is unreachable, artifacts opened before still open. A waiting push is saved and tried again, and is safe to repeat.
- Live sessions stay in Huxflux. A recording or picture of one can be pushed.

## Proving it is neutral

- **Two independent servers** before version 1: Huxflux in Rust, and the general agent system in TypeScript.
- **One public test suite** that checks any server or client through its API. It covers interrupted uploads, wrong hashes, two pushes at once, access to another tenant's artifacts, and pages that try to escape.
- **A third server that neither team wrote for itself,** the example, has to work with both without a change to them.
- A small example server that keeps artifacts in a folder, so others can start in minutes.
- The library has no dependency on other Huxflux code. `cargo xtask` checks this.

## Before we publish

1. **Name: decided.** Common Artifacts. "Open Artifacts" was used by at least four products, and is taken on npm.
2. **Licence: decided.** The specification, schemas, test suite, example server and libraries use MIT. Huxflux's own licence doesn't change.
3. **Working with others.** The Agent Artifact Protocol has similar aims and covers one server well. We cover moving artifacts between servers. Combining them may be better than having two, so we should talk to its author before version 1.

The general agent system is written in TypeScript and has no artifacts yet, so it can build on this protocol from the start. Nothing needs to be migrated.

## Libraries

JSON Schemas are the source. The types in every language are generated from them, and CI fails if they differ.

| Library | For | Contains |
|---|---|---|
| Rust crate | Huxflux | Types, hashing, client, server rules |
| TypeScript package | The general agent system and any web app | Types, hashing, client, server rules, and the isolated frame for showing pages |
| Test suite | Any server | A command that takes a server's address and a token |

- **The TypeScript server part is a set of functions on standard `Request` and `Response`,** so it works in any framework. The system supplies three things: who the person is, where files go and where rows go. Tenants and roles stay in its own code.
- Both libraries run the same examples and the same test suite, so they can't drift apart.

## Order

1. Package and hashes, used by Huxflux's own storage from the start.
2. **Next:** the core API, access, push, comments and data, with the TypeScript package, test suite and example server. The other system's builders comment on the [draft](../crates/commonartifacts/SPEC.md) first.
3. The general agent system connects. Show, push and pull work in both directions.
4. Events.
5. Name, licence and publication. Version 1 only after both systems have used it for real work.
