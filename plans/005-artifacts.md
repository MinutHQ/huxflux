# Artifacts

An artifact is **something an agent makes for people to look at, use or review**: a document, a small web app, a 3D model, a recording, or a running iOS simulator. What we learned from similar systems is in [006](./006-similar-systems.md).

**Stored artifacts follow an open protocol,** described in [007](./007-open-artifacts-protocol.md), so that other systems can show, create and exchange them. This document covers what is specific to Huxflux.

## The model

| Term | Meaning |
|---|---|
| **Artifact** | Has a title, a kind, an owner (an agent, and its project if it has one) and either versions or a live session |
| **Kind** | What it is and how it is shown, such as `markdown` or `acme.molecule` |
| **Version** | One saved, unchangeable set of files. Only stored artifacts have them. |
| **Live session** | A running thing on a machine that people watch and control. It has no versions. |
| **Capture** | A screenshot of a live session, saved as a stored artifact. Recordings come later |
| **Comment** | Feedback on a version, optionally attached to a place in it |

**Stored and live are the only two forms.** Every kind is one of them:

| Kind | Form | Files | Shown with |
|---|---|---|---|
| `markdown` | Stored | `.md` and images | The app's own renderer, never raw HTML |
| `html` | Stored | `index.html` and any other files | Isolated frame |
| `model` | Stored | `.glb` | Isolated frame with a built-in 3D viewer |
| `image`, `video`, `pdf` | Stored | One file | The app |
| `table` | Stored | `.csv` or `.json` | The app |
| `file` | Stored | Anything | Name, size and download. Used when a kind is unknown. |
| `web` | Live | | A development server on a machine |
| `simulator` | Live | | Video, touch and keys. iOS first, then Android. |

A plugin adds more kinds of either form. Built-in kinds are declared the same way as plugin kinds, so nothing about them is special.

## What agents do

Every worker has two tools:

```
publish_artifact(kind, title, files, id?, base_version?)   new, or a new version. Returns a picture and any errors
read_artifact(id?, version?)                               one artifact, or a list without an ID
```

Where a live kind works, there are also `open_artifact` (start or join a session) and `capture_artifact` (screenshot or recording). For the browser of the agent, this is built as `hux browser show`.

- **A new version names the one it is based on,** and is refused if someone published in between.
- **Files are passed by path,** so a large page or model doesn't use up the agent's context.
- The runner reads the files, inside the agent's workspace only, and sends them to the hub.
- **An artifact is a copy, not a link.** It still works after the workspace is removed. It is not committed to the repository unless someone asks.
- The answer to `publish_artifact` lets an agent see its page as a person would.
- Tools are listed only for kinds that work now: no iOS simulator without a Mac that has Xcode.

## Storage

- Files are stored by the hash of their content in the hub's data folder, never in the database. The same file is stored once. These are the hashes the protocol uses.
- A file is fully written before the version that uses it is saved. A crash can leave an unused file, never a version with a missing one.
- Unused files are removed later by a cleanup that first checks no version uses them.
- Uploads go in parts and can continue after a lost connection. There is a size limit per artifact and in total, and both can be changed.
- Large files are sent in ranges and never held whole in memory.

## Safety

**All artifact code is untrusted, whoever made it.** An agent may have copied something harmful from a web page it read.

1. **Isolated origin.** Files are served separately from the API, with a policy that gives the page an origin of its own. It can't read the app, its storage or its access token. An address works only for a signed-in client, for one artifact, for a short time.
2. **No network by default.** An artifact lists the hosts it needs and the user approves them. Private and local addresses are never allowed. Common libraries are bundled with Huxflux, so most artifacts need no network and work offline.
   A content policy alone doesn't stop everything: a page can still use WebRTC, and a browser may contact an address before refusing it. We use the newer `Connection-Allowlist` header where a browser has it. Where it is missing, the user is told, and pages that hold sensitive data aren't run without their consent.
3. **One way out.** A page can only send messages to the app, which can refuse.
4. **An artifact never speaks as the user.** A message from one is labelled as such. It can't create a grant, answer a question or approve a gate.
5. **Limits** on size, number of messages and running time. A page that hangs doesn't hang the app.

### Messages between a page and the app

We use **MCP Apps**, the official MCP extension for interfaces in a frame. Artifacts, plugin client parts and interfaces from other MCP servers share **one frame, one set of messages and one set of tests**. What MCP Apps lacks, we add as `huxflux/` messages.

| A page can | Rule |
|---|---|
| Use the app's theme and size | Always |
| Open a link | The user confirms |
| Send a message to the agent | The user confirms. Shown as coming from the artifact. |
| Call a tool | Only tools the artifact lists, and policy still decides |
| Save its own data, such as a filled-in form | Up to a size limit, kept per artifact |
| Offer a download | The user confirms |

A page works without these messages, so an exported artifact opens in any browser.

## Live sessions

```
client ◀──video, touch, keys──▶ hub ◀──runner connection──▶ runner ◀──▶ helper program ◀──▶ simulator
```

- **The simulator runs where it can:** a Mac with Xcode for iOS. The agent may work on another machine, such as a Linux sandbox. Its built app is then copied to the Mac.
- **The helper is a separate program** that the runner starts and watches. For iOS we begin with [serve-sim](https://github.com/expo/serve-sim), which is open source (Apache 2.0) and needs an Apple silicon Mac. It sits behind our own protocol, so it can be replaced.
- **States:** `starting`, `running`, `unreachable`, `stopped` or `failed` with a reason. As with turns, the state is one saved value.
- **Watching is shared, control is not.** Many can watch and one controls, either an agent or a person. A person can always take over, and the agent is told.
- A session with no viewers and no agent using it stops sending video at once, and stops completely after a while.
- **Slow viewers skip frames.** Video never waits in a queue and never delays messages about turns. It is not saved in the event log.
- Live sessions count towards a limit per machine, because each simulator uses much memory.
- `web` sessions go through the hub, so a phone can open a development server on a remote sandbox. They get an isolated origin too.

The browser of an agent works like this already, as in [009](./009-browser-control.md). [`live`](../crates/live/README.md) has the rules for watching and control, for simulators too. It isn't an artifact yet and has no saved state.

First version: video through the hub. A direct connection between client and machine can follow if measurements show a need.

## Comments and review

- A comment belongs to a version and may point to a place: quoted text, an element, an area of a picture, a moment in a video or a point on a 3D model.
- Comments are collected and sent to the agent together, as one message through the normal queue.
- After a new version, a comment stays with the old one and is shown on the new one if its place can still be found.
- An artifact can be **evidence for a task,** such as a recording of the working feature. A gate can require one, and can ask a person to approve it.

## Custom kinds

A plugin adds a kind in its manifest:

```toml
[[kinds]]
id = "acme.molecule"
name = "Molecule"
form = "stored"                       # or "live"
files = ["*.pdb", "*.cif"]
viewer = "client/molecule.html"       # shown in the isolated frame
instructions = "agents/molecule.md"   # tells agents when and how to use it
server = ["check", "preview"]         # optional
```

- **`viewer`** gets the files and shows them. It uses the same messages as any artifact, so it works in every client that supports frames.
- **`check`** says whether the files are valid before a version is saved, with an error the agent can act on.
- **`preview`** makes a small picture and a text description, for lists, phones and clients without a viewer.
- **A live kind** has a server part next to the runner instead. It starts the thing, sends video or a web address, and accepts input.
- A plugin can also offer **another viewer for an existing kind,** and the user chooses the default.
- If a plugin is removed, its artifacts stay as `file` with their preview.

## API

Stored artifacts use the [protocol's API](./007-open-artifacts-protocol.md#server-api), for our own clients too. Huxflux adds only what the protocol doesn't cover:

```
GET    /v1/artifacts?agent=…&project=…       find artifacts by who made them
POST   /v1/artifacts/{id}/view               a short-lived address to show it
GET    /v1/artifacts/{id}/export             a zip file that works on its own
POST   /v1/artifacts/{id}/live               start, stop, take control
WS     /v1/artifacts/{id}/stream             video and input
GET    /v1/kinds                             kinds, viewers and what this hub can run
GET    /v1/artifact-servers                  connected servers. Also POST and DELETE.
POST   /v1/artifacts/{id}/push               to a connected server
```

- Events: `artifact.created`, `artifact.versioned`, `artifact.commented`, `artifact.live_changed`, `artifact.removed`.
- **MCP:** outside agents can list and read artifacts as resources, limited to what they have access to.
- **A2A:** a stored artifact is returned as an A2A artifact, with its files and text description. A live session is returned as a link that needs sign-in.
- Every kind has a text description, so agents, command-line clients and screen readers get something useful.

## Sharing

Huxflux has one user, so it has no teams or roles. Whoever needs those pushes to a connected server. For everything else, see [publishing](#publishing-and-export).

## Where it lives

- **`artifacts`** is a feature crate after `agents`. It owns artifacts, versions, comments, kinds and the state of live sessions. `pulls` and `tasks` may use it.
- **`openartifacts`** holds the protocol: packages, hashes and messages. It uses no other Huxflux crate, so it can move to a repository of its own.
- **File storage** is its own crate, `files`, because messages have attachments too.
- **`live`** runs on the runner's side. It starts helpers and passes on video and input, and knows nothing about specific kinds.

## Tests

- A page can't read the app, its token or another artifact, can't reach a host that wasn't approved, and can't reach a local address, also not through WebRTC. Tested in each supported browser.
- Two updates based on the same version: one is saved, the other is refused, nothing is lost.
- The hub is killed at each step of saving a version. No version ever has a missing file.
- Cleanup during an upload never removes a file that is about to be used.
- A message from an artifact never creates a grant.
- A live session: runner lost, helper crashed, slow viewer, and two people taking control at once. A fake helper is used in CI, and a real simulator on a Mac before a release.
- **Budgets:** opening a stored artifact takes under 100 ms in the hub. Four live sessions don't noticeably delay turns.

## Publishing and export

**A proposal, except that export and Open Artifacts will be built.** An artifact has one button, Publish, with a list of destinations. None is needed: an artifact always works on the hub.

| Destination | Who can open it | Needs |
|---|---|---|
| **Export** | Whoever gets the file | Nothing. A folder or a `.zip` that opens without Huxflux, and one single file for a simple page or document |
| **A link to the hub** | Whoever has the link, while the hub is on | The hub's own [address at the relay](./004-protocols.md). The relay can't read it |
| **The user's own hosting** | Whoever has the link, always | A plugin, such as for Vercel, Cloudflare, GitHub Pages or a storage bucket |
| **An Open Artifacts server** | Whoever that server lets in | A connection, see [007](./007-open-artifacts-protocol.md) |

- **Only the user publishes.** An agent can ask, and the question shows the files and the destination. It is asked again for each new destination, not for each version, if the user chooses so.
- **One version is published.** A newer one goes out when the user says so, or by itself if they switched that on for this link.
- **A link to the hub** has a secret, random address, only shows this artifact, ends after 7 days unless changed, can have a password, and can be taken back at once. The page has the same limits as at home. Comments, chats and names of other things aren't shown.
- **A destination is a small contract for plugins:** publish these files, list what is published, remove it. The hub remembers what is where, so it can take everything back.
- **What was published can have been copied.** The app says so before the first time.

## Artifacts of the harness itself

Some harnesses can publish to their maker's servers: Claude Code to claude.ai, and Codex to Sites by OpenAI. Reported from their documentation, not tried.

- **The link is shown as an artifact** in the chat and in the list, with its title and where it lives. It opens at its home, with the user's own sign-in there. Huxflux never uses that sign-in and doesn't copy pages from there.
- **If the agent published a file from its workspace,** Huxflux keeps a copy of that version, as with its own artifacts. So it can be seen in the app, compared, commented and exported. What only works at its home, such as live data, doesn't work in the copy.
- **One setting says where agents make artifacts:** in Huxflux, at the harness's maker, or both. Otherwise an agent has two tools for the same thing, which costs tokens and splits the results.
- **To be tried:** what each adapter tells us about such a tool, and whether it can be switched off for a session.

## Order

1. Protocol packages, file storage, `markdown`, `html`, `image`, `file`, versions and the isolated frame. **Built,** with comments and evidence for tasks. What is left out is in the [README](../crates/artifacts/README.md#not-here-yet).
2. `model`, `video`, `pdf`, `table`, comments, captures and evidence for tasks.
3. `web` and `simulator` for iOS, then Android.
4. Connected servers: show, push and pull.
5. Kinds from plugins. The built-in kinds use the same declaration from step 1, so this only opens it up.
