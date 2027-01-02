import { type Extension, type Range, StateEffect, StateField } from "@codemirror/state"
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view"
import { Cursor } from "loro-crdt/base64"

import { fromBase64, toBase64 } from "../base64.ts"
import type { Person } from "../messages.ts"
import { colorOf, labelOf } from "../people.ts"
import type { Session } from "../session.ts"
import type { Places } from "./places.ts"

const LONGEST = 1024

/** Both ends of the selection. They stay with the words next to them, whatever others do before these. */
export function cursorOf(session: Session, places: Places, anchor: number, head: number): string | null {
  const ends: string[] = []
  for (const at of [anchor, head]) {
    const end = session.text.getCursor(places.toFile(at), 0)
    if (!end) return null
    ends.push(toBase64(end.encode()))
  }
  return ends.join(".")
}

/** What another editor says is not to be trusted. */
export function placesOf(session: Session, places: Places, cursor: string): [number, number] | null {
  if (cursor.length > LONGEST) return null
  try {
    const ends = cursor.split(".").map((end) => session.doc.getCursorPos(Cursor.decode(fromBase64(end)))?.offset)
    const [anchor, head] = ends
    if (ends.length !== 2 || anchor === undefined || head === undefined) return null
    return [places.toShown(anchor), places.toShown(head)]
  } catch {
    return null
  }
}

class Caret extends WidgetType {
  constructor(
    private name: string,
    private color: string,
    private isAgent: boolean,
  ) {
    super()
  }

  override eq(other: Caret): boolean {
    return other.name === this.name && other.color === this.color
  }

  toDOM(): HTMLElement {
    const caret = document.createElement("span")
    caret.className = "editor-caret"
    caret.style.setProperty("--person", this.color)
    caret.setAttribute("aria-hidden", "true")
    const label = caret.appendChild(document.createElement("span"))
    // An agent has just written what is above its cursor, and others want to read it.
    label.className = this.isAgent ? "editor-caret-name is-below" : "editor-caret-name"
    label.textContent = this.name
    return caret
  }

  override ignoreEvent(): boolean {
    return true
  }
}

const setCursors = StateEffect.define<DecorationSet>()

export const cursors: Extension = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(shown, change) {
    for (const effect of change.effects) if (effect.is(setCursors)) return effect.value
    return shown.map(change.changes)
  },
  provide: (field) => EditorView.decorations.from(field),
})

export function showPeople(view: EditorView, session: Session, places: Places, people: Person[]): void {
  const marks: Array<Range<Decoration>> = []
  const { length } = view.state.doc
  for (const person of people) {
    const found = person.cursor ? placesOf(session, places, person.cursor) : null
    if (!found) continue
    const [anchor, head] = found.map((place) => Math.min(Math.max(place, 0), length)) as [number, number]
    const color = colorOf(person.editor)
    if (anchor !== head) {
      const attributes = { style: `background-color: color-mix(in srgb, ${color} 25%, transparent)` }
      marks.push(Decoration.mark({ attributes }).range(Math.min(anchor, head), Math.max(anchor, head)))
    }
    marks.push(Decoration.widget({ widget: new Caret(labelOf(person), color, person.by.agent !== undefined), side: 1 }).range(head))
  }
  view.dispatch({ effects: setCursors.of(Decoration.set(marks, true)) })
}
