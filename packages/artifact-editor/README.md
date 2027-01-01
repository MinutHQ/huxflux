# artifact-editor

Edits an artifact together with other people and agents. It runs in a web page, or in a web view inside an app. Markdown today, pages next. See [plan 012](../../plans/012-editing-artifacts.md).

It has the document, the merging and the undo. The app around it has the buttons and the connection. The two only exchange messages.

```ts
import { ArtifactEditor, HubConnection } from "@huxflux/artifact-editor"

const connection = new HubConnection({ url: `${hub}/v1/artifacts/${id}/editing`, headers }, () => editor)
const editor = new ArtifactEditor(element, (report) => {
  connection.hear(report)
  if (report.type === "state") showPeople(report.people)
  if (report.type === "selection") showButtons(report.selection)
})
editor.start()
boldButton.onclick = () => editor.do({ type: "do", action: { name: "bold" } })
```

`HubConnection` is for web pages. With `fetch`, it can also go through [relay-client](../relay-client/README.md). With `storage: localStorage`, it keeps what couldn't be sent and sends it when the page is opened again. `lost` then gets the words that can't be sent any more. They aren't encrypted there, so leave it out on a computer that others use.

An app uses `edit` of the [SDK](../../crates/sdk/README.md#editing-artifacts), which does the same.

## Messages

All of them are JSON, and [messages.ts](./src/messages.ts) describes each field. Ignore a `type` that you don't know, because more kinds of documents will bring more.

| To the editor | |
|---|---|
| `open`, `news`, `offline` | What came from the hub, and that the connection is gone |
| `answer` | What became of a `send` |
| `do` | An action: `bold`, `heading`, `list`, `link`, `insert`, `undo` and others |
| `look` | Dark or light, size of the text, only reading |

| From the editor | |
|---|---|
| `ready` | Once, at the start |
| `connect`, `send` | Open the stream, or post something to the hub |
| `keep` | What the hub doesn't have yet. Save it until the next `keep`, because the page can end at any time |
| `state` | Who is there, whether everything has arrived, whether undo and redo do something |
| `selection` | Where the user is, and which buttons are on |
| `follow` | The user wants to open a link. The editor never does by itself |
| `closed`, `kept` | Editing is over, or words of the user that didn't fit in any more |

Colours and fonts are CSS variables, see [theme.ts](./src/markdown/theme.ts).

## Rules

- **The document is the file, letter for letter.** The editor shows Markdown nearly as it will look, and only changes what the user changes. It keeps `\r\n` and a byte order mark without showing them.
- **Nothing in a document runs or is loaded.** HTML in Markdown is shown as text, and a picture as its description. Links only open with a click, and only `http`, `https`, `mailto` and `tel`.
- **Formatted text is pasted as Markdown,** read without running or loading anything.
- **Undo only takes back what this window did.**
- **A cursor or name from somebody else is never trusted,** and never HTML.

## Why CodeMirror

It edits the source itself, so nothing is written again in another style. It is MIT, works on phones, with input methods and with screen readers, and only draws what is visible. Editors that look more like a word processor, such as those based on ProseMirror, turn the file into blocks and write all of it again.

## Try it

| Command | |
|---|---|
| `pnpm try` | Starts the [example hub](../../crates/example/README.md), and prints an address for two windows. Needs Rust |
| `pnpm build` | Makes `dist/try-markdown.html`, one file without a hub. It opens from the disk, and has two editors side by side |
| `pnpm test:browser` | Needs `cargo build -p huxflux-example` and Chromium from Playwright |

`pages/` is only for trying and testing. Nothing of it belongs to the package.
