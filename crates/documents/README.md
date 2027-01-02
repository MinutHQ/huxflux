# documents

Documents that several people and agents change at the same time. A plain library: it knows no hub, people or files. [Plan 012](../../plans/012-editing-artifacts.md) says what it is for.

**Public surface**

| Item | What it does |
|---|---|
| `Document` | `new` from a file, `open` from what was saved, `receive` what an editor did, `merge` a new version of the file, and `written` as a file again |
| `Kind` | What is in it: Markdown or HTML |
| `merged` | Puts two changes of one file together, without a document |
| `LARGEST` | 2 MB, for the file |

## A page

The tree `page` has a part for each element that is more than some words, and for the words between them. A part is a map:

| Key | |
|---|---|
| `b` | Spaces and comments in front of it |
| `o`, `c` | Its start and end tag, as in the file |
| `t` | Its words as source, with tags such as `<b>` in them |
| `x` | The whole source of what can't be edited by hand, such as a script or a drawing |
| `a:title`, `s:color` | An attribute or style that somebody changed. `false` takes it out. It is put into the tag when the page is written |

What is before the first and after the last part is in the map `around`, and only the hub changes it. Slides and frames will be parts like all others.

## Rules

- **What nobody touched stays letter for letter.** A Markdown document is one text, the file itself, so nothing is ever written again in another style.
- **What an editor sends is JSON, never Loro's own format.** Of 320,000 broken updates in that format, Loro refused nearly all, but 106 stopped it with a panic. And 92 were accepted, after which the saved document lacked a part that the open one still had. In JSON, `checking` can look at each step first. It allows an editor to insert and remove text in its own name. In a page also to move parts, and to change a few attributes and styles. It can't add a script, or reach beyond its part. A tag is source, though: whoever may edit could write `onclick` into one, as they could publish a page with it. It never runs in the editor, only in the finished page, which is isolated anyway.
- **Everybody else gets what this crate writes,** in Loro's format, and only that is saved.
- **Every call into Loro catches a panic.** After one, the document is `is_harmed`, and whoever has it opens the saved one again.
- **Merging a file compares words** with the version that it is based on. If both sides changed the same words, both are there. Nobody's work disappears without a trace. In a page, it first finds out which part is which, so that one that was moved keeps what others write in it. What an agent took out stays if somebody has changed it meanwhile.
