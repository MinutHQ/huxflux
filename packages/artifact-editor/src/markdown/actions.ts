import type { ChangeSpec, EditorState, Line, TransactionSpec } from "@codemirror/state"
import type { EditorView } from "@codemirror/view"

import type { Action, TextSelection } from "../messages.ts"
import type { Session } from "../session.ts"
import { linkTarget, safeUrl } from "./safe.ts"
import { MARKS, around, selectionOf } from "./selection.ts"

type Mark = TextSelection["marks"][number]
type List = NonNullable<TextSelection["list"]>

/** Everything that makes a line a heading, quote or list. */
const SIGNS = /^(?:\s{0,3}>\s?)*(?:\s{0,3}#{1,6}[ \t]+|\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?)?/

/** Where the first words begin. Signs in front of them can be hidden, so nobody would expect to write there. */
export const firstPlace = (state: EditorState): number => behindSigns(state, 0)

function behindSigns(state: EditorState, at: number): number {
  const { from, text } = state.doc.lineAt(at)
  return Math.max(at, from + (SIGNS.exec(text)?.[0].length ?? 0))
}

const START = /^(\s*)((?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?)?/

export function act(view: EditorView, session: Session, action: Action): void {
  if (action.name === "focus") return view.focus()
  if (action.name === "blur") return view.contentDOM.blur()
  if (view.state.readOnly) return
  if (action.name === "undo" || action.name === "redo") {
    session[action.name]()
    return
  }
  const change = changeFor(view.state, action)
  if (change) view.dispatch({ ...change, scrollIntoView: true, userEvent: "input" })
}

export function changeFor(state: EditorState, action: Action): TransactionSpec | null {
  switch (action.name) {
    case "bold":
    case "italic":
    case "strike":
    case "code":
      return mark(state, action.name)
    case "heading":
      return lines(state, (line) => {
        const old = /^\s{0,3}#{1,6}(?:\s+|$)/.exec(line.text)?.[0] ?? ""
        return { old, insert: action.level === 0 ? "" : `${"#".repeat(action.level)} ` }
      })
    case "list":
      return list(state, action.kind)
    case "quote": {
      const isQuoted = selectionOf(state).quote
      return lines(state, (line) => {
        const old = isQuoted ? (/^\s{0,3}>\s?/.exec(line.text)?.[0] ?? "") : ""
        return { old, insert: isQuoted ? "" : "> " }
      })
    }
    case "link":
      return link(state, action.url)
    case "insert":
      return state.replaceSelection(action.text)
    default:
      return null
  }
}

function mark(state: EditorState, name: Mark): TransactionSpec {
  const { node: wanted, sign } = MARKS[name]
  const from = behindSigns(state, state.selection.main.from)
  const to = Math.max(from, state.selection.main.to)
  const marked = around(state, from, to).find((node) => node.name === wanted)
  if (marked) {
    const first = marked.firstChild
    const last = marked.lastChild
    if (!first || !last) return {}
    return { changes: [{ from: first.from, to: first.to }, { from: last.from, to: last.to }] }
  }
  const word = from === to ? state.wordAt(from) : null
  const start = word?.from ?? from
  const end = word?.to ?? to
  const text = state.sliceDoc(start, end)
  // Signs next to a space wouldn't be read as such.
  const left = start + (text.length - text.trimStart().length)
  const right = Math.max(left, end - (text.length - text.trimEnd().length))
  const changes = [{ from: left, insert: sign }, { from: right, insert: sign }]
  const moved = (at: number) => Math.min(Math.max(at, left), right) + sign.length
  return { changes, selection: { anchor: moved(from), head: moved(to) } }
}

function lines(
  state: EditorState,
  prefix: (line: Line, place: number) => { at?: number; old: string; insert: string },
): TransactionSpec {
  const { from, to } = state.selection.main
  const changes: ChangeSpec[] = []
  const last = state.doc.lineAt(to).number
  const first = state.doc.lineAt(from).number
  let place = 0
  for (let number = first; number <= last; number += 1) {
    const line = state.doc.line(number)
    // An empty line between others stays one.
    if (first !== last && line.text.trim() === "") continue
    const { at = 0, old, insert } = prefix(line, place)
    place += 1
    if (old !== insert) changes.push({ from: line.from + at, to: line.from + at + old.length, insert })
  }
  return { changes, selection: state.selection.map(state.changes(changes), 1) }
}

function list(state: EditorState, kind: List): TransactionSpec {
  const isOne = selectionOf(state).list === kind
  return lines(state, (line, place) => {
    const [, indent = "", old = ""] = START.exec(line.text) ?? []
    const signs = { bullet: "- ", ordered: `${place + 1}. `, task: "- [ ] " }
    return { at: indent.length, old, insert: isOne ? "" : signs[kind] }
  })
}

function link(state: EditorState, url: string): TransactionSpec | null {
  const { from, to } = state.selection.main
  const known = around(state, from, to).find((node) => node.name === "Link")
  const old = known?.getChild("URL")
  if (url === "" && known) {
    const [first, second] = known.getChildren("LinkMark")
    if (!first || !second) return null
    return { changes: [{ from: first.from, to: first.to }, { from: second.from, to: known.to }] }
  }
  const safe = safeUrl(url)
  if (safe === null) return null
  const target = linkTarget(safe)
  if (old) return { changes: { from: old.from, to: old.to, insert: target } }
  const text = state.sliceDoc(from, to) || safe
  const insert = `[${text}](${target})`
  return { changes: { from, to, insert }, selection: { anchor: from + insert.length } }
}
