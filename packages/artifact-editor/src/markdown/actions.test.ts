import { markdown } from "@codemirror/lang-markdown"
import { EditorSelection, EditorState } from "@codemirror/state"
import { GFM } from "@lezer/markdown"
import { expect, test } from "vitest"

import type { Action } from "../messages.ts"
import { changeFor, firstPlace } from "./actions.ts"
import { selectionOf } from "./selection.ts"

/** `|` is where the cursor is. Two are the ends of a selection. */
function state(marked: string): EditorState {
  const [before = "", middle = "", after] = marked.split("|")
  const doc = before + middle + (after ?? "")
  const head = after === undefined ? before.length : before.length + middle.length
  const extensions = [markdown({ extensions: GFM })]
  return EditorState.create({ doc, selection: EditorSelection.single(before.length, head), extensions })
}

function after(marked: string, action: Action): string | null {
  const before = state(marked)
  const change = changeFor(before, action)
  return change && before.update(change).state.doc.toString()
}

test.each<[string, Action, string]>([
  ["a |word| here", { name: "bold" }, "a **word** here"],
  ["a wo|rd here", { name: "bold" }, "a **word** here"],
  ["a| word |here", { name: "italic" }, "a *word* here"],
  ["a **wo|rd** here", { name: "bold" }, "a word here"],
  ["a ~~wo|rd~~ here", { name: "strike" }, "a word here"],
  ["wo|rd", { name: "code" }, "`word`"],
  ["|# title", { name: "bold" }, "# **title**"],
  ["|# title|", { name: "italic" }, "# *title*"],
  ["|- [ ] one", { name: "bold" }, "- [ ] **one**"],
  ["tit|le\ntext", { name: "heading", level: 2 }, "## title\ntext"],
  ["### tit|le", { name: "heading", level: 1 }, "# title"],
  ["# tit|le", { name: "heading", level: 0 }, "title"],
  ["|a\n\nb|", { name: "list", kind: "ordered" }, "1. a\n\n2. b"],
  ["- |a\n- b|", { name: "list", kind: "task" }, "- [ ] a\n- [ ] b"],
  ["- |a\n- b|", { name: "list", kind: "bullet" }, "a\nb"],
  ["|a", { name: "quote" }, "> a"],
  ["> |a", { name: "quote" }, "a"],
  ["the |map|", { name: "link", url: "https://a.b/c d(1)" }, "the [map](<https://a.b/c%20d(1)>)"],
  ["the [m|ap](https://a.b)", { name: "link", url: "https://c.d" }, "the [map](https://c.d)"],
  ["the [m|ap](https://a.b)", { name: "link", url: "" }, "the map"],
])("%j and %j", (before, action, expected) => {
  expect(after(before, action)).toBe(expected)
})

test.each([
  ["# Title", 2],
  ["### Title", 4],
  ["- [x] done", 6],
  ["> quoted", 2],
  ["> ## Both", 5],
  ["words", 0],
  ["#no title", 0],
  ["", 0],
])("the cursor is first behind the signs of %j", (text, place) => {
  expect(firstPlace(state(`|${text}\nmore`))).toBe(place)
})

test.each(["javascript:alert(1)", " java\nscript:alert(1)", "data:text/html,x", "vbscript:x", "file:///etc/passwd"])(
  "%j can't become a link",
  (url) => expect(after("|a|", { name: "link", url })).toBeNull(),
)

test("the selection says what buttons show", () => {
  expect(selectionOf(state("- [ ] a [**b|**](https://a.b)"))).toMatchObject({ list: "task", marks: ["bold"], link: "https://a.b" })
  expect(selectionOf(state("## a|\n\nb"))).toMatchObject({ heading: 2, marks: [], list: null, quote: false, link: null })
  expect(selectionOf(state("> 1. a|"))).toMatchObject({ list: "ordered", quote: true })
  expect(selectionOf(state("[a|](javascript:x)")).link).toBeNull()
})
