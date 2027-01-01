import { EditorView } from "@codemirror/view"

import { ArtifactEditor, type Action, type Command, type Report } from "../src"

declare global {
  interface Window {
    /** What each editor has, for tests. */
    shown: () => string[]
  }
}

window.shown = () =>
  Array.from(document.querySelectorAll<HTMLElement>(".cm-editor"), (box) => EditorView.findFromDOM(box)?.state.doc.toString() ?? "")

const BUTTONS: Array<{ text: string; label: string; action: () => Action | null; isOn?: string }> = [
  { text: "\u21b6", label: "Undo", action: () => ({ name: "undo" }) },
  { text: "\u21b7", label: "Redo", action: () => ({ name: "redo" }) },
  { text: "B", label: "Bold", action: () => ({ name: "bold" }), isOn: "bold" },
  { text: "I", label: "Italic", action: () => ({ name: "italic" }), isOn: "italic" },
  { text: "S", label: "Strikethrough", action: () => ({ name: "strike" }), isOn: "strike" },
  { text: "<>", label: "Code", action: () => ({ name: "code" }), isOn: "code" },
  { text: "H1", label: "Heading 1", action: () => ({ name: "heading", level: 1 }), isOn: "h1" },
  { text: "H2", label: "Heading 2", action: () => ({ name: "heading", level: 2 }), isOn: "h2" },
  { text: "\u2022", label: "List", action: () => ({ name: "list", kind: "bullet" }), isOn: "bullet" },
  { text: "1.", label: "Numbered list", action: () => ({ name: "list", kind: "ordered" }), isOn: "ordered" },
  { text: "\u2610", label: "Tasks", action: () => ({ name: "list", kind: "task" }), isOn: "task" },
  { text: "\u201c", label: "Quote", action: () => ({ name: "quote" }), isOn: "quote" },
  { text: "Link", label: "Link", action: askForLink, isOn: "link" },
]

function askForLink(): Action | null {
  const url = prompt("Address of the link. Leave it empty to remove the link.", "https://")
  return url === null ? null : { name: "link", url }
}

export function make<Name extends keyof HTMLElementTagNameMap>(
  name: Name,
  parent: Element,
  className = "",
  text = "",
): HTMLElementTagNameMap[Name] {
  const made = parent.appendChild(document.createElement(name))
  if (className) made.className = className
  if (text) made.textContent = text
  return made
}

/** An editor with the buttons that an app would have. It only uses the messages, as an app does. */
export class Pane {
  readonly box: HTMLElement
  readonly header: HTMLElement
  private editor: ArtifactEditor
  private buttons = new Map<string, HTMLButtonElement>()
  private people: HTMLElement
  private status: HTMLElement
  private notice: HTMLElement

  constructor(
    parent: Element,
    title: string,
    private carry: (report: Report) => void,
  ) {
    this.box = make("section", parent, "pane")
    this.box.setAttribute("aria-label", title)
    this.header = make("header", this.box)
    make("h2", this.header, "", title)
    this.people = make("span", this.header, "people")
    this.status = make("span", this.header, "status")
    this.status.setAttribute("role", "status")
    const bar = make("div", this.box, "bar")
    bar.setAttribute("role", "toolbar")
    for (const { text, label, action, isOn } of BUTTONS) this.addButton(bar, text, label, action, isOn ?? label)
    this.notice = make("p", this.box, "notice")
    this.notice.hidden = true
    this.editor = new ArtifactEditor(make("div", this.box, "editor"), (report) => this.hear(report))
    const dark = matchMedia("(prefers-color-scheme: dark)")
    dark.addEventListener("change", () => this.do({ type: "look", dark: dark.matches }))
    this.do({ type: "look", dark: dark.matches })
  }

  private addButton(bar: Element, text: string, label: string, action: () => Action | null, key: string): void {
    const button = make("button", bar, "", text)
    button.type = "button"
    button.title = label
    button.setAttribute("aria-label", label)
    // So the editor keeps the selection, and a phone its keyboard.
    button.onmousedown = (event) => event.preventDefault()
    button.onclick = () => {
      const wanted = action()
      if (wanted) this.do({ type: "do", action: wanted })
    }
    this.buttons.set(key, button)
  }

  get channel(): ArtifactEditor {
    return this.editor
  }

  start(): void {
    this.editor.start()
  }

  do(command: Command): void {
    this.editor.do(command)
  }

  private hear(report: Report): void {
    if (report.type === "state") this.showState(report)
    else if (report.type === "selection") this.showSelection(report.selection)
    else if (report.type === "follow") window.open(report.url, "_blank", "noopener,noreferrer")
    else if (report.type === "closed") this.say(report.message)
    else if (report.type === "kept") this.say(`The document began again. Your words that didn't fit in:\n${report.text}`)
    this.carry(report)
  }

  private say(text: string): void {
    this.notice.textContent = text
    this.notice.hidden = false
  }

  private showState({ connected, unsent, canUndo, canRedo, version, people }: Extract<Report, { type: "state" }>): void {
    const waiting = unsent ? "Changes wait here" : "Offline"
    this.status.textContent = connected ? (unsent ? "Sending" : `Version ${version}`) : waiting
    this.status.classList.toggle("offline", !connected)
    this.buttons.get("Undo")!.disabled = !canUndo
    this.buttons.get("Redo")!.disabled = !canRedo
    this.people.replaceChildren()
    for (const person of people) make("span", this.people, "person", person.name).style.background = person.color
  }

  private showSelection(selection: Extract<Report, { type: "selection" }>["selection"]): void {
    const on = new Set<string>([...selection.marks, `h${selection.heading}`])
    if (selection.list) on.add(selection.list)
    if (selection.quote) on.add("quote")
    if (selection.link) on.add("link")
    for (const { label, isOn } of BUTTONS) {
      if (isOn) this.buttons.get(isOn ?? label)?.setAttribute("aria-pressed", String(on.has(isOn)))
    }
  }
}
