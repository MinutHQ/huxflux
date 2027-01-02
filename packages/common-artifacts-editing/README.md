# @common-artifacts/editing

Lets people and agents change the same artifact at the same time. For the server of any system that keeps [Common Artifacts](../common-artifacts/README.md), in Node 22.18 or later. In the browser, [@common-artifacts/editor](../artifact-editor/README.md) goes with it.

```ts
import { answerEditing, createEditing } from "@common-artifacts/editing"

const editing = createEditing({ artifacts }) // from `createArtifacts`

// For `/artifacts/{id}/editing`, `/editing/changes` and `/editing/cursor`, after you have signed in the caller:
const response = await answerEditing(editing, { request, caller, artifact, rest: "changes", device: "Mac" })

// An agent that worked on an earlier version. What people wrote since then stays.
await editing.publish(agent, { artifact, basedOn, title, text, files })

// Or step by step, while everybody watches. All steps become one version.
const work = await editing.work(agent, artifact, "for Ada")
await work.replace("# Trip", "# Autumn trip")
await work.write(await revised(work.read())) // the whole file is fine too
await work.done() // or `work.leave()` after a failure

await editing.close() // before the server stops, so that everything becomes a version
```

[common-artifacts-example](../common-artifacts-example/README.md) is a whole system with it.

- **Every version is an ordinary one** of the SDK, by whoever wrote last. One is made a minute after the last change, 10 minutes after the first, or 5 seconds after the last person has left. `timing` changes that.
- **An agent at work** is there like a person, with its name where it made its last step. A step can be a word or a whole section, and arrives as one change. `replace` needs text that is in the file exactly once, and says so if it isn't. What people write meanwhile stays, and is in the agent's version too. Their undo never takes back what the agent did.
- **Access is asked for** with each change, and every 30 seconds for those who only watch. Call `checkAccess` when you take it away.
- **The merging is the same code as in a Huxflux hub,** [documents](../../crates/documents) as WebAssembly. Nothing else of Huxflux is in it. `pnpm wasm` builds it, and needs Rust and `wasm-bindgen`.

## The API

Everything an editor needs. Base64 is in the standard alphabet, and the changes are those of [Loro](https://loro.dev).

| | |
|---|---|
| `GET …/editing?document=&editor=&has=` | Server-Sent Events. The three are for somebody who was there before |
| `POST …/editing/changes` | `{ document, editor, changes }`, answers 204. `changes` is the text of Loro's `exportJsonUpdates`. Sending it again is safe |
| `POST …/editing/cursor` | `{ document, editor, cursor }`, answers 204 |

The first event is `open`, and all others are `news`. [messages.ts](./src/messages.ts) has their fields. Errors are `{ error: { code, message } }`. After `not_open`, open it again.

## Not there yet

- **Documents are in memory.** All editors of an artifact have to reach the same process. If that process crashes, what isn't in a version is lost, unless an editor still has it. A Huxflux hub keeps every change in its database.
- **If the WebAssembly part crashes,** every open document fails until the process starts again.
- Only Markdown and HTML, up to 2 MB.
