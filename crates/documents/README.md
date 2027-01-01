# documents

Documents that several people and agents change at the same time. A plain library: it knows no hub, people or files. [Plan 012](../../plans/012-editing-artifacts.md) says what it is for.

**Public surface**

| Item | What it does |
|---|---|
| `Document` | `new` from a file, `open` from what was saved, `receive` what an editor did, `merge` a new version of the file, and `written` as a file again |
| `Kind` | What is in it. Markdown today |
| `merged` | Puts two changes of one text together, without a document |
| `LARGEST` | 2 MB, for the file |

## Rules

- **What nobody touched stays letter for letter.** A Markdown document is one text, the file itself, so nothing is ever written again in another style.
- **What an editor sends is JSON, never Loro's own format.** Of 320,000 broken updates in that format, Loro refused nearly all, but 106 stopped it with a panic. And 92 were accepted, after which the saved document lacked a part that the open one still had. In JSON, `checking` can look at each step first. It allows an editor to insert and remove text in its own name, and nothing else.
- **Everybody else gets what this crate writes,** in Loro's format, and only that is saved.
- **Every call into Loro catches a panic.** After one, the document is `is_harmed`, and whoever has it opens the saved one again.
- **Merging a file compares words** with the version that it is based on. If both sides changed the same words, both are there. Nobody's work disappears without a trace.
