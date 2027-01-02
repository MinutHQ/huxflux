import { EditorView } from "@codemirror/view"

import { ArtifactEditor, pictureAddress, type Action, type Command, type PageSelection, type Report } from "../src/index.ts"
import { StyleBar } from "./styleBar.ts"

declare global {
  interface Window {
    /** What each editor has, for tests. */
    shown: () => string[]
  }
}

window.shown = () =>
  Array.from(document.querySelectorAll<HTMLElement>(".cm-editor"), (box) => EditorView.findFromDOM(box)?.state.doc.toString() ?? "")

interface Button {
  text: string
  label: string
  action: () => Action | null | Promise<Action | null>
  isOn?: string
}

const BUTTONS: Button[] = [
  { text: "\u21b6", label: "Undo", action: () => ({ name: "undo" }) },
  { text: "\u21b7", label: "Redo", action: () => ({ name: "redo" }) },
  { text: "B", label: "Bold", action: () => ({ name: "bold" }), isOn: "bold" },
  { text: "I", label: "Italic", action: () => ({ name: "italic" }), isOn: "italic" },
  { text: "S", label: "Strikethrough", action: () => ({ name: "strike" }), isOn: "strike" },
  { text: "<>", label: "Code", action: () => ({ name: "code" }), isOn: "code" },
  { text: "H1", label: "Heading 1", action: () => ({ name: "heading", level: 1 }), isOn: "h1" },
  { text: "H2", label: "Heading 2", action: () => ({ name: "heading", level: 2 }), isOn: "h2" },
  { text: "Link", label: "Link", action: askForLink, isOn: "link" },
]

const FOR_TEXT: Button[] = [
  { text: "\u2022", label: "List", action: () => ({ name: "list", kind: "bullet" }), isOn: "bullet" },
  { text: "1.", label: "Numbered list", action: () => ({ name: "list", kind: "ordered" }), isOn: "ordered" },
  { text: "\u2610", label: "Tasks", action: () => ({ name: "list", kind: "task" }), isOn: "task" },
  { text: "\u201c", label: "Quote", action: () => ({ name: "quote" }), isOn: "quote" },
]

const FOR_PAGES: Button[] = [
  { text: "Picture", label: "Picture", action: askForPicture },
  { text: "\u2191", label: "Move up", action: () => ({ name: "move", to: "before" }) },
  { text: "\u2193", label: "Move down", action: () => ({ name: "move", to: "after" }) },
  { text: "Copy", label: "Duplicate", action: () => ({ name: "duplicate" }) },
  { text: "Remove", label: "Remove", action: () => ({ name: "remove" }) },
  { text: "Around", label: "Select what is around it", action: () => ({ name: "select", block: "around" }) },
]

function askForLink(): Action | null {
  const url = prompt("Address of the link. Leave it empty to remove the link.", "https://")
  return url === null ? null : { name: "link", url }
}

/** A picture from the device, as an app would choose one. */
async function askForPicture(): Promise<Action | null> {
  const input = document.createElement("input")
  input.type = "file"
  input.accept = "image/*"
  const file = await new Promise<File | undefined>((done) => {
    input.onchange = () => done(input.files?.[0])
    input.oncancel = () => done(undefined)
    input.click()
  })
  return file ? { name: "picture", url: await pictureAddress(file), alt: "" } : null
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
  private styles: StyleBar | null = null
  private all: Button[]

  constructor(
    parent: Element,
    title: string,
    private carry: (report: Report) => void,
    kind: "markdown" | "html" = "markdown",
  ) {
    this.all = [...BUTTONS, ...(kind === "html" ? FOR_PAGES : FOR_TEXT)]
    this.box = make("section", parent, "pane")
    this.box.setAttribute("aria-label", title)
    this.header = make("header", this.box)
    make("h2", this.header, "", title)
    this.people = make("span", this.header, "people")
    this.status = make("span", this.header, "status")
    this.status.setAttribute("role", "status")
    const bar = make("div", this.box, "bar")
    bar.setAttribute("role", "toolbar")
    for (const { text, label, action, isOn } of this.all) this.addButton(bar, text, label, action, isOn ?? label)
    if (kind === "html") this.styles = new StyleBar(this.box, (action) => this.do({ type: "do", action }))
    this.notice = make("p", this.box, "notice")
    this.notice.hidden = true
    this.editor = new ArtifactEditor(make("div", this.box, "editor"), (report) => this.hear(report))
    const dark = matchMedia("(prefers-color-scheme: dark)")
    dark.addEventListener("change", () => this.do({ type: "look", dark: dark.matches }))
    this.do({ type: "look", dark: dark.matches })
  }

  private addButton(bar: Element, text: string, label: string, action: Button["action"], key: string): void {
    const button = make("button", bar, "", text)
    button.type = "button"
    button.title = label
    button.setAttribute("aria-label", label)
    // So the editor keeps the selection, and a phone its keyboard.
    button.onmousedown = (event) => event.preventDefault()
    button.onclick = async () => {
      const wanted = await action()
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
    else if (report.type === "page") this.showPage(report)
    else if (report.type === "follow") window.open(report.url, "_blank", "noopener,noreferrer")
    else if (report.type === "closed") this.say(report.message)
    else if (report.type === "kept") this.say(`The document began again. Your words that didn't fit in:\n${report.text}`)
    this.carry(report)
  }

  private showPage({ hasScripts, isEmpty }: Extract<Report, { type: "page" }>): void {
    if (isEmpty) this.say("Scripts make this page, and they are off here. Ask the agent to change it.")
    else if (hasScripts) this.say("The scripts of this page are off while you edit. What they make isn't shown.")
  }

  say(text: string): void {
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
    for (const person of people) make("span", this.people, "person", `${person.name}, ${person.device}`).style.background = person.color
  }

  private showBlock(selection: PageSelection): void {
    this.styles?.show(selection)
    const needsBlock = ["Picture", "Move up", "Move down", "Duplicate", "Remove", "Select what is around it"]
    for (const label of needsBlock) this.buttons.get(label)!.disabled = selection.block === null
  }

  private showSelection(selection: Extract<Report, { type: "selection" }>["selection"]): void {
    const on = new Set<string>([...selection.marks, `h${selection.heading}`])
    if (selection.kind === "page") this.showBlock(selection)
    else {
      if (selection.list) on.add(selection.list)
      if (selection.quote) on.add("quote")
    }
    if (selection.link) on.add("link")
    for (const { label, isOn } of this.all) {
      if (isOn) this.buttons.get(isOn ?? label)?.setAttribute("aria-pressed", String(on.has(isOn)))
    }
  }
}
