# A small system with Common Artifacts

A server, a web page and a Mac app where people and a pretend agent edit documents and pages together. It uses only the `@common-artifacts` packages and nothing of Huxflux.

```console
$ pnpm install --filter @common-artifacts/example...
$ pnpm --filter @common-artifacts/editing wasm
$ pnpm --filter @common-artifacts/example start
```

Then open http://127.0.0.1:4800, and a second window as somebody else: http://127.0.0.1:4800/#as=grace. `PORT` changes the port.

The second command needs [Rust](https://rustup.rs), and says which `wasm-bindgen` to install if it is missing. It is only needed once, and after changes of `crates/documents`.

- **Everything is in memory** and is gone when it stops.
- **Anybody can be anybody.** Only this computer can reach it. A real system signs people in.
- **The agent is pretend.** It changes one thing after the other, such as a title, a tick or a new card, and everybody sees where it works. All its steps become one version.

| | |
|---|---|
| [server/home.ts](./server/home.ts) | What a system does with the SDK: create, list, publish, go back to a version |
| [server/api.ts](./server/api.ts) | Its API |
| [web/ArtifactScreen.tsx](./web/ArtifactScreen.tsx) | The editor in React, from the parts of [@common-artifacts/react](../common-artifacts-react/README.md) |
| [web/embed.ts](./web/embed.ts) | Only the editor, for the web view of an app |
| [mac](./mac) | A Mac app around it, with its own toolbar and inspector |

`pnpm test:browser` tries all of it with two people.

## The Mac app

Needs Xcode 16 or later, and the server from above. In this folder:

```console
$ mac/build.sh
$ open "mac/.build/Common Artifacts.app"
```

File > New Window gives a second window, which can be somebody else. View > Appearance changes between light and dark. `COMMON_ARTIFACTS_SERVER` changes the address of the server, such as `http://127.0.0.1:4900`. `swift test --package-path mac` runs its tests.

What you write without a connection is kept by the page, and sent when you open the document again. The server itself forgets everything when it stops.

## In an app

Show `http://127.0.0.1:4800/embed.html?artifact={id}&as=ada&device=Mac` in a web view. The app has the buttons and panels.

- The page sends each [`Report`](../artifact-editor/src/messages.ts) to the message handler `editor`: `ready`, `state`, `selection`, `page`, `follow`, `closed`, `kept`.
- The app calls `artifactEditor.do(command)`, such as `{"type":"do","action":{"name":"bold"}}` or `{"type":"look","dark":true}`.
- Call `artifactEditor.end()` before the web view goes away.

| API, with the header `x-person: ada` | |
|---|---|
| `GET /api/people` | `[{ id, name }]` |
| `GET /api/artifacts`, `GET /api/artifacts/{id}` | `{ id, title, kind, version, updatedAt, updatedBy }`. `kind` is `markdown` or `html` |
| `POST /api/artifacts` | `{ "kind": "markdown" }` makes a new one |
| `GET /api/artifacts/{id}/versions` | `[{ id, by, isAgent, createdAt }]`, the newest first |
| `POST /api/artifacts/{id}/versions/{version}/restore` | Goes back to it, as a new version |
| `POST /api/artifacts/{id}/agent` | Lets the agent edit. Answers when it is done |
