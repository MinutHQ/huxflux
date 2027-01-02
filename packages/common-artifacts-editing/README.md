# @common-artifacts/editing

Lets people and agents change the same artifact at the same time. For the server of any system that keeps [Common Artifacts](../common-artifacts/README.md), in Node 22.18 or later. In the browser, [@common-artifacts/editor](../artifact-editor/README.md) goes with it.

```ts
import { answerEditing, createEditing } from "@common-artifacts/editing"

const editing = createEditing({ artifacts, documents }) // `artifacts` from `createArtifacts`, `documents` is below
await editing.resume() // once, when the server starts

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
- **Show `saved` versions as usual.** Call `published` after a version was made in another way, so that people who edit get it at once.
- **The merging is the same code as in a Huxflux hub,** [documents](../../crates/documents) as WebAssembly. Nothing else of Huxflux is in it. `pnpm wasm` builds it, and needs Rust and `wasm-bindgen`.

## Surviving a restart

Give it a `DocumentStore`, and a crash or a deployment loses nothing that an editor was told has arrived. Editors go on in the same document, with their undo. Without one, a crash loses what isn't in a version yet, up to ten minutes of somebody who never pauses.

One table is enough. What is in `entry` is only for the SDK. It has text and names of people, so protect it like your artifacts.

```sql
CREATE TABLE live_documents (
  number bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  artifact text NOT NULL,
  entry bytea NOT NULL
);
CREATE INDEX live_documents_artifact ON live_documents (artifact, number);
```

| Function | |
|---|---|
| `load(artifact)` | All entries, `ORDER BY number` |
| `append(artifact, entries)` | One `INSERT` with all of them, in this order |
| `replace(artifact, entry)` | Deletes those of this artifact and inserts one, in a transaction |
| `remove(artifact)`, `list()` | Deletes those of this artifact, and names every artifact that has some |

- **Return only when it is committed.** Editors hear "arrived" right after, and others see the change only then.
- **While the store fails,** editors keep what they wrote and send it again.
- **`context` isn't saved,** because only you know if it may be. If your host needs it, give it back with `callerOf`.
- **Test yours:** `for (const { name, run } of documentStoreTests(open)) it(name, run)`, from `@common-artifacts/editing/testing`. `MemoryDocuments` is one for your other tests.

## The API

Everything an editor needs is in [the standard](https://github.com/MinutHQ/huxflux/blob/HEAD/crates/commonartifacts/SPEC.md#10-editing-together), and [messages.ts](./src/messages.ts) has the fields.

## Not there yet

- **All editors of an artifact have to reach the same process.** With several, send each artifact always to the same one. During a deployment, stop the old process before the new one takes over, or two of them make versions at the same time.
- **If the WebAssembly part crashes,** every open document fails until the process starts again.
- Only Markdown and HTML, up to 2 MB.
