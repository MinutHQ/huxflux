import { Annotation, EditorState, type Extension, Text, type TransactionSpec } from "@codemirror/state"
import { EditorView } from "@codemirror/view"
import type { LoroEventBatch } from "loro-crdt/base64"

import type { Session } from "../session.ts"
import type { Places } from "./places.ts"
import { cleanText } from "./safe.ts"

/** What came from others, or from taking something back. It is in the document already. */
const fromSession = Annotation.define<boolean>()

/** Without its help, CodeMirror would also take a lone `\r` for a line break, and the file would differ. */
export const asText = (text: string): Text => Text.of(text.split("\n"))

/** What the document can't hold never gets into the editor. */
const clean = EditorState.transactionFilter.of((change) => {
  if (!change.docChanged || change.annotation(fromSession)) return change
  const changes: Array<{ from: number; to: number; insert: Text }> = []
  let isClean = true
  let end = 0
  let moved = 0
  change.changes.iterChanges((from, to, _from, _to, inserted) => {
    const text = inserted.toString()
    const insert = cleanText(text)
    isClean &&= insert === text
    changes.push({ from, to, insert: asText(insert) })
    end = from + moved + insert.length
    moved += insert.length - (to - from)
  })
  if (isClean) return change
  const again: TransactionSpec = { changes, selection: { anchor: end }, scrollIntoView: true }
  return [again]
})

/** What the user does in the editor goes into the document. */
export function binding(session: Session, places: Places): Extension {
  const pass = EditorView.updateListener.of(({ docChanged, transactions, view }) => {
    if (!docChanged) return
    for (const change of transactions) {
      if (!change.docChanged || change.annotation(fromSession)) continue
      const parts: Array<{ from: number; to: number; insert: string }> = []
      change.changes.iterChanges((from, to, _from, _to, inserted) => {
        const insert = inserted.toString().replaceAll("\n", places.added)
        parts.push({ from: places.toFile(from), to: places.toFile(to), insert })
      })
      // From the end, so that the places before stay right.
      for (const { from, to, insert } of parts.reverse()) {
        if (to > from) session.text.delete(from, to - from)
        if (insert !== "") session.text.insert(from, insert)
      }
      if (places.hasReturns || places.added === "\r\n") places.look()
      session.commit()
    }
    if (!isSame(view, session, places)) queueMicrotask(() => showAgain(view, places))
  })
  return [clean, pass]
}

/** What others did, or what was taken back, goes into the editor. Returns where there are new words. */
export function show(view: EditorView, session: Session, places: Places, event: LoroEventBatch): Array<[number, number]> {
  const changes: Array<{ from: number; to: number; insert: Text }> = []
  let hasReturns = places.hasReturns
  for (const { diff } of event.events) {
    if (diff.type !== "text") continue
    let at = 0
    for (const { retain, delete: gone, insert } of diff.diff) {
      const from = places.toShown(at)
      at += retain ?? gone ?? 0
      if (gone !== undefined) changes.push({ from, to: places.toShown(at), insert: Text.empty })
      if (insert === undefined) continue
      hasReturns ||= insert.includes("\r")
      changes.push({ from, to: from, insert: asText(insert.replaceAll("\r\n", "\n")) })
    }
  }
  if (hasReturns) places.look()
  const added = addedBy(changes)
  const last = event.by === "local" ? (added.at(-1)?.[1] ?? null) : null
  view.dispatch({
    changes,
    annotations: fromSession.of(true),
    ...(last === null ? {} : { selection: { anchor: last }, scrollIntoView: true }),
  })
  if (isSame(view, session, places)) return added.filter(([from, to]) => to > from)
  showAgain(view, places)
  return []
}

/** From where to where each change is in the new text. */
function addedBy(changes: Array<{ from: number; to: number; insert: Text }>): Array<[number, number]> {
  let moved = 0
  return changes.map(({ from, to, insert }) => {
    const start = from + moved
    moved += insert.length - (to - from)
    return [start, start + insert.length]
  })
}

/** With `\r\n`, others can have taken away only one half of it. */
function isSame(view: EditorView, session: Session, places: Places): boolean {
  const { doc } = view.state
  if (!places.hasReturns) return doc.length === places.length
  return doc.toString() === places.shown
}

/** The document is always right. */
function showAgain(view: EditorView, places: Places): void {
  places.look()
  const [old, text] = [view.state.doc.toString(), places.shown]
  let start = 0
  while (start < old.length && start < text.length && old[start] === text[start]) start += 1
  let same = 0
  const most = Math.min(old.length, text.length) - start
  while (same < most && old[old.length - 1 - same] === text[text.length - 1 - same]) same += 1
  const changes = { from: start, to: old.length - same, insert: asText(text.slice(start, text.length - same)) }
  view.dispatch({ changes, annotations: fromSession.of(true) })
}
