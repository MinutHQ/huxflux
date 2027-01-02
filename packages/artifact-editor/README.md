# @common-artifacts/editor

Edits an artifact together with other people and agents. It runs in a web page, or in a web view inside an app. Markdown and HTML pages. See [plan 012](../../plans/012-editing-artifacts.md).

It has the document, the merging and the undo. The app around it has the buttons and the connection. The two only exchange messages.

```ts
import { ArtifactEditor, EditingConnection } from "@common-artifacts/editor"

const connection = new EditingConnection({ url: `${home}/artifacts/${id}/editing`, headers }, () => editor)
const editor = new ArtifactEditor(element, (report) => {
  connection.hear(report)
  if (report.type === "state") showPeople(report.people)
  if (report.type === "selection") showButtons(report.selection)
})
editor.start()
boldButton.onclick = () => editor.do({ type: "do", action: { name: "bold" } })
```

It needs no setup in Vite and others: its WebAssembly is part of the script. In React, take [@common-artifacts/react](../common-artifacts-react/README.md).

`EditingConnection` is for web pages, and works with every server that has [the editing API](../common-artifacts-editing/README.md). A Huxflux hub keeps files elsewhere, so give it `files: "…/v1/files/"`. With `fetch`, it can also go through [relay-client](../relay-client/README.md). With `storage: localStorage`, it keeps what couldn't be sent and sends it when the page is opened again. `lost` then gets the words that can't be sent any more. They aren't encrypted there, so leave it out on a computer that others use.

An app uses `edit` of the [SDK](../../crates/sdk/README.md#editing-artifacts), which does the same.

## Messages

All of them are JSON, and [messages.ts](./src/messages.ts) describes each field. Ignore a `type` that you don't know, because more kinds of documents will bring more.

| To the editor | |
|---|---|
| `open`, `news`, `offline` | What came from the hub, and that the connection is gone |
| `answer` | What became of a `send` |
| `do` | An action: `bold`, `heading`, `list`, `link`, `insert`, `undo` and others. For pages also `style`, `picture`, `alt`, `move`, `duplicate`, `remove` and `select`. One that can't be saved does nothing, such as a style with `url()` |
| `loaded` | The file that a page asked for |
| `look` | Dark or light, size of the text, only reading |

| From the editor | |
|---|---|
| `ready` | Once, at the start |
| `connect`, `send` | Open the stream, or post something to the hub |
| `keep` | What the hub doesn't have yet. Save it until the next `keep`, because the page can end at any time |
| `state` | Who is there, whether everything has arrived, whether undo and redo do something |
| `selection` | Where the user is, and which buttons are on. In a page also the block, what it is in, and its styles |
| `page` | Once for a page: whether it has scripts, which are off now, and whether anything in it can be edited by hand |
| `load` | A page needs a picture, font or style sheet of the artifact. `EditingConnection` and the SDK answer it |
| `follow` | The user wants to open a link. The editor never does by itself |
| `closed`, `kept` | Editing is over, or words of the user that didn't fit in any more |

Colours and fonts are CSS variables, see [theme.ts](./src/markdown/theme.ts).

## Rules

- **The document is the file, letter for letter.** The editor shows Markdown nearly as it will look, and only changes what the user changes. It keeps `\r\n` and a byte order mark without showing them.
- **Nothing in a document runs or is loaded.** HTML in Markdown is shown as text, and a picture as its description. Links only open with a click, and only `http`, `https`, `mailto` and `tel`.
- **Formatted text is pasted as Markdown,** read without running or loading anything.
- **Undo only takes back what this window did.**
- **Words of an agent fade in** one after the other, in its colour. That is only a look: they are in the document at once, and nothing that a person types waits for it. It needs `agent` in the `changed` message, and with reduced motion only the colour is seen.
- **A cursor or name from somebody else is never trusted,** and never HTML.

## Pages

- **The user types in the page itself,** moves blocks by dragging or with Alt and the arrow keys, and changes their colours and spacing with the app's buttons. Escape selects the whole block, and then what is around it.
- **What nobody touched stays letter for letter,** also with missing end tags. A page is a tree of parts, and each part keeps its own source. What a button changes is an attribute or style of that one tag.
- **The page is in a frame that runs no scripts and asks no server.** The browser enforces it, whatever is in the file. The editor also shows no handlers, no addresses of links, and nothing from elsewhere.
- **What comes in by pasting is words, links, bold and the like.** No styles, pictures or scripts.
- **Safari** hides what happens in a frame without scripts from the page around it. There, only the frame's own rules stop scripts.

| Only as a whole, or not at all | |
|---|---|
| Drawings, videos, forms, frames of other pages | Can be moved and removed. An agent changes what is in them |
| What a script makes | Isn't there while somebody edits. The app should say so if `hasScripts` |
| Pictures from elsewhere | An empty box, because asking for them would tell that server who edits |
| Selecting | Inside one block |
| Splitting, joining or changing the same link at once | The words of one of both can get lost or come apart |
| Very unusual HTML | `cannot_be_edited`. Above 2 MB or 20,000 parts `too_large_to_edit` |

## Why CodeMirror

For Markdown. It edits the source itself, so nothing is written again in another style. It is MIT, works on phones, with input methods and with screen readers, and only draws what is visible. Editors that look more like a word processor, such as those based on ProseMirror, turn the file into blocks and write all of it again.

## Try it

| Command | |
|---|---|
| `pnpm try`, `pnpm try --page` | Starts the [example hub](../../crates/example/README.md), and prints an address for two windows with a document or a page. Needs Rust |
| `pnpm build:page` | Makes `dist-pages/try-markdown.html`, one file without a hub. It opens from the disk, and has two editors side by side. With `PAGE=try-html.html`, the same for a page |
| `pnpm test:browser` | Needs `cargo build -p huxflux-example` and Chromium from Playwright |

`pages/` is only for trying and testing. Nothing of it belongs to the package.
