import { Cursor, type TreeID } from "loro-crdt/base64"

import { fromBase64, toBase64 } from "../base64.ts"
import type { Person } from "../messages.ts"
import { colorOf, labelOf } from "../people.ts"
import type { Session } from "../session.ts"
import type { Selected } from "./leaf.ts"
import type { Mark } from "./overlay.ts"
import type { Parts } from "./parts.ts"
import type { Screen } from "./screen.ts"

const LONGEST = 1024

/** A block, and the places in its words if the cursor is there. */
export function cursorOf(parts: Parts, id: TreeID, selected: Selected | null): string {
  const text = selected && parts.now(id).text
  if (!text) return id
  const ends = [selected.anchor, selected.head].map((place) => text.getCursor(place, 0))
  return [id, ...ends.map((end) => (end ? toBase64(end.encode()) : ""))].join("~")
}

/** What another editor says is not to be trusted. */
function read(session: Session, cursor: string): { id: TreeID; selected: Selected | null } | null {
  const [id, anchor, head] = cursor.length > LONGEST ? [] : cursor.split("~")
  if (!id || !/^\d{1,10}@\d{1,20}$/.test(id)) return null
  const place = (end: string | undefined) => (end ? session.doc.getCursorPos(Cursor.decode(fromBase64(end)))?.offset : undefined)
  try {
    const [from, to] = [place(anchor), place(head)]
    const selected = from === undefined || to === undefined ? null : { anchor: from, head: to }
    return { id: id as TreeID, selected }
  } catch {
    return null
  }
}

export function marksOf(session: Session, screen: Screen, people: Person[]): Mark[] {
  return people.flatMap((person) => {
    const found = person.cursor ? read(session, person.cursor) : null
    const shown = found && screen.get(found.id)
    if (!shown?.element?.isConnected) return []
    const mark = { name: labelOf(person), color: colorOf(person.editor) }
    if (!found?.selected || !shown.leaf) return [{ ...mark, boxes: [shown.element.getBoundingClientRect()], caret: null }]
    const { anchor, head } = found.selected
    const caret = shown.leaf.boxes({ anchor: head, head }).at(-1) ?? null
    return [{ ...mark, boxes: anchor === head ? [] : shown.leaf.boxes(found.selected), caret }]
  })
}
