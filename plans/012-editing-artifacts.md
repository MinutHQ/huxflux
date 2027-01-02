# Editing artifacts together

People change an artifact by hand, several at once and together with agents. Everyone sees it as it happens. **First for Markdown and simple HTML pages.** Presentations, designs and 3D models follow.

## What opens how

| Artifact | Saved as | Opens as |
|---|---|---|
| Document | Markdown | The document |
| Page | HTML | The page |
| Presentation | HTML, one block for each slide | List of slides, the slide, and a mode to present |
| Design | HTML, one block for each frame | Canvas to zoom, with frames, layers and properties |
| 3D model | GLB | Viewer |

There is no format of our own. A presentation or design is an `html` artifact with a `layout` field in its manifest. Whoever doesn't know the field shows a page.

## Who builds what

- **One shared part** runs inside the web view: selecting, typing, dragging and merging. HTML needs a web view in each app anyway, and merging must work the same everywhere.
- **Everything around it is native** in each app: toolbar, slides, layers and properties. They talk to the shared part with a small set of messages.
- **The hub** keeps what is being edited, passes changes on, checks who may do it, and saves versions.

## How changes are merged

With [Loro](https://github.com/loro-dev/loro) (MIT). It is written in Rust, so the hub and the web view run the same code. We tried it against Yjs, which more projects use:

| Two people at once | Yjs, nested elements | Yjs, flat list | Loro |
|---|---|---|---|
| Both move the same element | **It is there twice** | Right | Right |
| One moves it, the other types in it | **The typing is lost** | Right | Right |
| A into B, and B into A | Not tried | **Both disappear**, unless we add rules | Right |
| 5,000 elements: open | Not tried | 64 to 85 ms | 93 to 162 ms |
| 5,000 elements: size | Not tried | 455 to 470 KB | 186 KB |
| Code to load, compressed | 29 KB | 29 KB | **1 MB** |

These are single runs on one computer with somewhat different content, so the times only show that both are fast enough. An app brings the 1 MB along, and a website loads it only when someone edits.

## Rules

- **Scripts of the page are off while it is edited.** Otherwise a stranger's page could change the editor, or edit in someone's name. What only exists after a script has run can't be edited by hand. The editor says so, and the agent can change it.
- **What nobody touched stays as it was in the file,** letter for letter. Writing out the whole page again would change quotes, spaces and missing end tags.
- **Changing needs `write`.** The hub checks each change, and ends the connection of whoever loses access.
- **Versions stay the base.** The hub saves one after a pause in editing and when the last person leaves, and names everyone who took part. Each can be restored.
- **An agent works as before,** with files. The hub compares its new version with the one it is based on, and merges the difference into what is being edited. Nobody has to choose a side.
- **Undo** takes back only one's own changes.
- **Without a connection,** editing goes on and is merged later. The device keeps what the hub doesn't have yet, also when the app is closed.
- **Cursors and names** are only shown, never saved.
- **What someone typed is never an instruction** to an agent, like comments.

## Other systems

Live editing becomes an optional feature of [Common Artifacts](./007-common-artifacts-protocol.md), in a package of its own, because the main one has no dependencies. A system without it works as today: one version after another. For servers in TypeScript it is [`@common-artifacts/editing`](../packages/common-artifacts-editing/README.md), with the hub's own merging as WebAssembly, and the editor is `@common-artifacts/editor`. Neither needs anything of Huxflux. It is added to the specification once it works between two hubs.

## Steps

1. [x] Markdown: shared text, cursors, versions, agents, connection lost and back
2. [x] The same in native apps, with the SDK, at home and through the relay
3. [x] HTML: text, pictures, links, colours and spacing, moving and removing blocks
4. [ ] The same with an artifact that lives in another system
5. [ ] Presentations, then designs
6. [ ] 3D: viewing can come at any time. Editing later: for changing the shape, the steps and measurements that made the model have to be saved too

## What turned out while building Markdown

- **The document is the file itself as one text,** edited with [CodeMirror](https://codemirror.net) (MIT) and shown nearly as it will look. Editors that turn Markdown into blocks, such as those based on ProseMirror, write all of it again when somebody saves, in their own style.
- **Editors send changes as JSON, and the hub checks each step.** Loro's own format can't be taken from strangers: of 320,000 broken updates, 106 made it panic, and 92 were accepted although the document then lost a part when it was saved. The hub still sends and saves that format, because it wrote it.
- **What was written offline is sent in the name of its editor,** by the SDK or the page, before a new editor begins. A device that was paired anew is somebody else for the hub, and so is a document that nobody has used for seven days. Then it can't be merged, and the app offers the words to the user.
- **The protocol names one person for a version.** Here a version can name everyone who took part. Other systems can't see the rest yet.
- **Agents can publish up to 200 versions.** Those that people make by editing don't count, or an hour of editing would use them up.

## What turned out while building pages

- **A page is a tree of parts, and each keeps its own source.** So a page stays letter for letter, also with missing end tags. 598 real pages and 200,000 random ones came out exactly as they went in. What a button changes is saved next to the tag, and put into it when the file is written.
- **Words in one paragraph are one text with their tags in it,** such as `<b>`. Two people can write in it at once. If both change the same link at the same moment, it can come apart.
- **The editor draws the page itself,** in a frame that runs no scripts and asks no server. Pictures of the artifact come as data, and those from elsewhere are an empty box.
- **The new version of an agent is compared by parts.** One that was moved keeps what people write in it. With the same words in many places, it first looks for what is exactly the same.
- **Loro makes the hub 7 MB larger** (75 to 82 MB, compressed 30 to 33 MB).
- **Slides, frames and layers** can use the same parts and messages. Nothing of them is built.

| Limit | |
|---|---|
| A version is saved | One minute after the last change, or ten minutes after the first. Five seconds after the last person left |
| Small steps are kept | Seven days after the last use |
| Size and people | 2 MB and 50 people. A page also at most 20,000 parts |
| Kept on the device | Until it is sent. What can't be sent: 30 days |

## Open

- What a page's scripts make can't be seen while editing. Showing the finished page next to it could help
- Selecting reaches only to the end of a block
- Whether these limits are right
- Loro's format must be readable for as long as artifacts are. Versions are plain files, so at worst only unfinished edits are lost.
