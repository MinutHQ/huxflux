import { defaultKeymap, indentLess, indentMore } from "@codemirror/commands"
import { markdown, markdownKeymap } from "@codemirror/lang-markdown"
import { Compartment, EditorState, Prec } from "@codemirror/state"
import { EditorView, drawSelection, keymap } from "@codemirror/view"
import { GFM } from "@lezer/markdown"
import type { LoroEventBatch } from "loro-crdt/base64"

import type { Action, Person, TextSelection } from "../messages.ts"
import { arrive } from "../arriving.ts"
import type { Session } from "../session.ts"
import { act, firstPlace } from "./actions.ts"
import { asText, binding, show } from "./binding.ts"
import { cursorOf, cursors, showPeople } from "./cursors.ts"
import { Places } from "./places.ts"
import { paste } from "./paste.ts"
import { preview } from "./preview.ts"
import { linkAt, selectionOf } from "./selection.ts"
import { theme } from "./theme.ts"

export interface MarkdownHost {
  selected(selection: TextSelection): void
  follow(url: string): void
}

/** Markdown as it is written, shown nearly as it will look. */
export class MarkdownView {
  private view: EditorView
  private places: Places
  private locked = new Compartment()
  private hadFocus = false

  constructor(
    parent: HTMLElement,
    private session: Session,
    private host: MarkdownHost,
    isLocked: boolean,
  ) {
    this.places = new Places(session.text)
    const extensions = [
      this.locked.of(EditorState.readOnly.of(isLocked)),
      this.keys(),
      markdown({ extensions: GFM, addKeymap: false }),
      drawSelection(),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({
        "aria-label": "Document",
        spellcheck: "true",
        autocorrect: "on",
        autocapitalize: "sentences",
      }),
      preview,
      cursors,
      paste,
      theme,
      binding(session, this.places),
      this.watch(),
    ]
    const state = EditorState.create({ doc: asText(this.places.shown), extensions })
    this.view = new EditorView({ parent, state: state.update({ selection: { anchor: firstPlace(state) } }).state })
    host.selected(selectionOf(this.view.state))
  }

  private keys() {
    const does = (action: Action) => () => {
      this.act(action)
      return true
    }
    return Prec.high(
      keymap.of([
        { key: "Mod-z", run: does({ name: "undo" }), preventDefault: true },
        { key: "Mod-Shift-z", run: does({ name: "redo" }), preventDefault: true },
        { key: "Mod-y", run: does({ name: "redo" }), preventDefault: true },
        { key: "Mod-b", run: does({ name: "bold" }) },
        { key: "Mod-i", run: does({ name: "italic" }) },
        { key: "Mod-e", run: does({ name: "code" }) },
        // Without a list, Tab goes on to the next button, for those who use only the keyboard.
        { key: "Tab", run: (view) => selectionOf(view.state).list !== null && indentMore(view) },
        { key: "Shift-Tab", run: (view) => selectionOf(view.state).list !== null && indentLess(view) },
        ...markdownKeymap,
        ...defaultKeymap,
      ]),
    )
  }

  private watch() {
    return [
      EditorView.updateListener.of(({ docChanged, selectionSet, focusChanged, state, view }) => {
        if (!docChanged && !selectionSet && !focusChanged) return
        const { anchor, head } = state.selection.main
        // Who goes to another window stays visible at the place where they were.
        this.hadFocus ||= view.hasFocus
        if (this.hadFocus) this.session.point(cursorOf(this.session, this.places, anchor, head))
        this.host.selected(selectionOf(state))
      }),
      EditorView.domEventHandlers({
        click: (event, view) => {
          const at = event.metaKey || event.ctrlKey ? view.posAtCoords({ x: event.clientX, y: event.clientY }) : null
          const url = at === null ? null : linkAt(view.state, at)
          if (url) this.host.follow(url)
          return url !== null
        },
        // The menu of a browser or phone has its own undo, which would also take back what others did.
        beforeinput: (event) => {
          if (event.inputType !== "historyUndo" && event.inputType !== "historyRedo") return false
          event.preventDefault()
          this.act({ name: event.inputType === "historyUndo" ? "undo" : "redo" })
          return true
        },
      }),
    ]
  }

  act(action: Action): void {
    act(this.view, this.session, action)
  }

  changed(event: LoroEventBatch, agent: string | null): void {
    const added = show(this.view, this.session, this.places, event)
    if (agent) arrive(this.rangesOf(added), agent)
  }

  /** What of these places is on the screen. */
  private rangesOf(places: Array<[number, number]>): Range[] {
    const { from: top, to: bottom } = this.view.viewport
    return places.flatMap(([from, to]) => {
      if (to <= top || from >= bottom) return []
      const range = document.createRange()
      const [start, end] = [this.view.domAtPos(Math.max(from, top), 1), this.view.domAtPos(Math.min(to, bottom), -1)]
      range.setStart(start.node, start.offset)
      range.setEnd(end.node, end.offset)
      return [range]
    })
  }

  showPeople(people: Person[]): void {
    showPeople(this.view, this.session, this.places, people)
  }

  lock(isLocked: boolean): void {
    this.view.dispatch({ effects: this.locked.reconfigure(EditorState.readOnly.of(isLocked)) })
  }

  measure(): void {
    this.view.requestMeasure()
  }

  end(): void {
    this.view.destroy()
  }
}
